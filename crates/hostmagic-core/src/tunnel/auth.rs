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
/// to receive `?code=...&state=...` from `https://app.hostmagic.app/auth/desktop`.
pub async fn start_loopback_auth_listener(
    expected_state: String,
) -> Result<(u16, oneshot::Receiver<Result<String>>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .context("Failed to bind local loopback callback listener")?;
    let port = listener.local_addr()?.port();
    let (tx, rx) = oneshot::channel();

    tokio::spawn(async move {
        let accept_res = tokio::time::timeout(Duration::from_secs(180), listener.accept()).await;
        let Ok(Ok((mut stream, _))) = accept_res else {
            let _ = tx.send(Err(anyhow!("Desktop sign-in timed out. Please try again.")));
            return;
        };

        let mut reader = BufReader::new(&mut stream);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).await.is_err() {
            let _ = tx.send(Err(anyhow!("Failed to read desktop auth callback")));
            return;
        }

        let target_path = request_line.split_whitespace().nth(1).unwrap_or("/");

        let parsed = Url::parse(&format!("http://127.0.0.1{target_path}")).ok();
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
            "<!doctype html><html><body style='font-family:system-ui;background:#0a0a0a;color:#f4f3ee;padding:32px'><h2>HostMagic Desktop Connected</h2><p>You can close this tab.</p></body></html>"
        } else {
            let _ = tx.send(Err(anyhow!(
                "Invalid OAuth state or missing authorization code"
            )));
            "<!doctype html><html><body style='font-family:system-ui;background:#0a0a0a;color:#f4f3ee;padding:32px'><h2>Sign-in Failed</h2><p>State mismatch. Please retry from HostMagic Desktop.</p></body></html>"
        };

        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_html.len(),
            body_html
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.flush().await;
    });

    Ok((port, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_project_path_deterministically() {
        let h1 = hash_project_path(Path::new("/tmp/demo-app"));
        let h2 = hash_project_path(Path::new("/tmp/demo-app"));
        assert_eq!(h1.len(), 64);
        assert_eq!(h1, h2);
        assert!(h1.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
