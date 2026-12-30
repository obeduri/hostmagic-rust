use crate::registry::get_registry_dir;
use crate::tunnel::DesktopAuthSession;
use anyhow::{Context, Result, anyhow};
use rand::RngExt;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use url::Url;

pub fn auth_session_path() -> PathBuf {
    get_registry_dir().join("auth.json")
}

pub fn load_auth_session() -> Option<DesktopAuthSession> {
    let raw = fs::read_to_string(auth_session_path()).ok()?;
    let session: DesktopAuthSession = serde_json::from_str(&raw).ok()?;
    if session.access_token.trim().is_empty() {
        return None;
    }
    Some(session)
}

pub fn save_auth_session(session: &DesktopAuthSession) -> Result<()> {
    let path = auth_session_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(session)?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, &json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if fs::rename(&tmp, &path).is_err() {
        fs::write(&path, &json)?;
        let _ = fs::remove_file(&tmp);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn clear_auth_session() -> Result<()> {
    let path = auth_session_path();
    if path.exists() {
        fs::remove_file(&path)?;
    }
    Ok(())
}

/// Computes a stable 64-character lowercase SHA-256 hex digest of a project path
/// so the backend can bind a persistent tunnel slug per `(userId, projectPathHash)`.
pub fn hash_project_path(path: &Path) -> String {
    let canonical = crate::canonicalize_clean(path).unwrap_or_else(|_| path.to_path_buf());
    let normalized = canonical.to_string_lossy().to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn generate_login_state() -> String {
    let mut rng = rand::rng();
    let mut bytes = [0u8; 16];
    for b in &mut bytes {
        *b = rng.random();
    }
    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Starts a temporary localhost HTTP callback server on an ephemeral port (`127.0.0.1:0`)
/// to receive `?code=...&state=...` from `https://hostmagic.app/auth/desktop`.
pub async fn start_loopback_auth_listener(
    expected_state: String,
) -> Result<(u16, oneshot::Receiver<Result<String>>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .context("Failed to bind local loopback callback listener")?;
    let port = listener.local_addr()?.port();
    let (tx, rx) = oneshot::channel();

    tokio::spawn(async move {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(180);

        loop {
            let now = tokio::time::Instant::now();
            if now >= deadline {
                let _ = tx.send(Err(anyhow!("Desktop sign-in timed out. Please try again.")));
                return;
            }

            let accept_res = tokio::time::timeout(deadline - now, listener.accept()).await;
            let Ok(Ok((mut stream, _))) = accept_res else {
                let _ = tx.send(Err(anyhow!("Desktop sign-in timed out. Please try again.")));
                return;
            };

            let mut reader = BufReader::new(&mut stream);
            let mut request_line = String::new();
            let read_ok =
                tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut request_line))
                    .await;
            let Ok(Ok(bytes_read)) = read_ok else {
                continue;
            };
            if bytes_read == 0 {
                // Speculative/preconnect empty TCP connection from browser; keep listening.
                continue;
            }

            let mut parts = request_line.split_whitespace();
            let method = parts.next().unwrap_or("");
            let target_path = parts.next().unwrap_or("/");

            if method.eq_ignore_ascii_case("OPTIONS") {
                let preflight = "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Private-Network: true\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(preflight.as_bytes()).await;
                let _ = stream.flush().await;
                continue;
            }

            let parsed = Url::parse(&format!("http://127.0.0.1{target_path}")).ok();
            let path_only = parsed.as_ref().map(|u| u.path()).unwrap_or("/");
            if path_only != "/callback" && path_only != "/" {
                // Ignore auxiliary browser requests such as /favicon.ico.
                let not_found =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(not_found.as_bytes()).await;
                let _ = stream.flush().await;
                continue;
            }

            let code = parsed.as_ref().and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "code")
                    .map(|(_, v)| v.to_string())
            });
            let state = parsed.as_ref().and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "state")
                    .map(|(_, v)| v.to_string())
            });

            let body_html = if state.as_deref() == Some(expected_state.as_str())
                && let Some(c) = code
                && !c.trim().is_empty()
            {
                let _ = tx.send(Ok(c));
                "<!doctype html><html><head><meta charset='utf-8'><title>HostMagic Desktop Connected</title></head><body style='font-family:system-ui,-apple-system,sans-serif;background:#0a0a0a;color:#f4f3ee;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;padding:24px'><div style='max-width:440px;border:1.5px solid #2a2a2a;padding:28px;background:#111'><h2 style='margin:0 0 10px;font-size:20px'>HostMagic Desktop Connected</h2><p style='margin:0;color:#b8b6ad;line-height:1.5'>You are signed in and ready to create 1-click public tunnels. You can close this browser tab and return to HostMagic Desktop.</p></div></body></html>"
            } else {
                let _ = tx.send(Err(anyhow!(
                    "Invalid OAuth state or missing authorization code"
                )));
                "<!doctype html><html><head><meta charset='utf-8'><title>Sign-in Failed</title></head><body style='font-family:system-ui,-apple-system,sans-serif;background:#0a0a0a;color:#f4f3ee;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;padding:24px'><div style='max-width:440px;border:1.5px solid #e5484d;padding:28px;background:#111'><h2 style='margin:0 0 10px;font-size:20px'>Sign-in Failed</h2><p style='margin:0;color:#b8b6ad;line-height:1.5'>State mismatch or missing code. Please close this tab and retry from HostMagic Desktop.</p></div></body></html>"
            };

            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Private-Network: true\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body_html.len(),
                body_html
            );
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
            return;
        }
    });

    Ok((port, rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    #[test]
    fn hashes_project_path_deterministically() {
        let h1 = hash_project_path(Path::new("/tmp/demo-app"));
        let h2 = hash_project_path(Path::new("/tmp/demo-app"));
        assert_eq!(h1.len(), 64);
        assert_eq!(h1, h2);
        assert!(h1.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[tokio::test]
    async fn loopback_listener_ignores_preflight_and_favicon_before_callback() {
        let expected_state = "teststate123".to_string();
        let (port, rx) = start_loopback_auth_listener(expected_state.clone())
            .await
            .expect("bind listener");

        // 1. Empty speculative preconnect
        let preconnect = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        drop(preconnect);

        // 2. OPTIONS preflight
        let mut opt_stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        opt_stream
            .write_all(b"OPTIONS /callback HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut buf = [0u8; 256];
        let n = opt_stream.read(&mut buf).await.unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).contains("204 No Content"));

        // 3. /favicon.ico
        let mut fav_stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        fav_stream
            .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let n = fav_stream.read(&mut buf).await.unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).contains("404 Not Found"));

        // 4. Actual callback
        let mut cb_stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        cb_stream
            .write_all(
                format!("GET /callback?code=abc999&state={expected_state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        let n = cb_stream.read(&mut buf).await.unwrap();
        assert!(String::from_utf8_lossy(&buf[..n]).contains("200 OK"));

        let received = rx.await.unwrap().expect("should receive code");
        assert_eq!(received, "abc999");
    }
}
