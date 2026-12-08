use crate::registry::get_registry_dir;
use anyhow::{Context, Result, anyhow};
use std::fs;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;
use tokio_stream::StreamExt;

const CLOUDFLARED_RELEASE_BASE: &str =
    "https://github.com/cloudflare/cloudflared/releases/latest/download";

pub fn cloudflared_bin_dir() -> PathBuf {
    get_registry_dir().join("bin")
}

pub fn cloudflared_bin_name() -> &'static str {
    if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    }
}

pub fn cloudflared_bin_path() -> PathBuf {
    cloudflared_bin_dir().join(cloudflared_bin_name())
}

/// Checks `~/.hostmagic/bin/cloudflared[.exe]` first, then searches system `PATH`.
pub fn find_existing_cloudflared() -> Option<PathBuf> {
    let managed = cloudflared_bin_path();
    if managed.is_file() {
        return Some(managed);
    }

    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(cloudflared_bin_name());
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Resolves the official GitHub Releases asset name for the current OS and architecture.
pub fn cloudflared_release_asset(os: &str, arch: &str) -> Result<(&'static str, bool)> {
    match (os, arch) {
        ("windows", "x86_64" | "aarch64") => Ok(("cloudflared-windows-amd64.exe", false)),
        ("macos", "aarch64") => Ok(("cloudflared-darwin-arm64.tgz", true)),
        ("macos", "x86_64") => Ok(("cloudflared-darwin-amd64.tgz", true)),
        ("linux", "x86_64") => Ok(("cloudflared-linux-amd64", false)),
        ("linux", "aarch64") => Ok(("cloudflared-linux-arm64", false)),
        _ => Err(anyhow!(
            "Unsupported platform for automatic cloudflared download: {os}/{arch}"
        )),
    }
}

/// Ensures `cloudflared` is available locally, silently downloading the official
/// GitHub Release into `~/.hostmagic/bin/` if missing and reporting progress via `on_progress`.
pub async fn ensure_cloudflared_binary<F>(on_progress: F) -> Result<PathBuf>
where
    F: Fn(u64, Option<u64>) + Send + Sync + 'static,
{
    if let Some(existing) = find_existing_cloudflared() {
        return Ok(existing);
    }

    let (asset_name, is_tgz) =
        cloudflared_release_asset(std::env::consts::OS, std::env::consts::ARCH)?;
    let url = format!("{CLOUDFLARED_RELEASE_BASE}/{asset_name}");

    let bin_dir = cloudflared_bin_dir();
    fs::create_dir_all(&bin_dir)
        .with_context(|| format!("Failed to create {}", bin_dir.display()))?;

    let client = reqwest::Client::builder()
        .user_agent(format!("Hostmagic/{}", crate::HOSTMAGIC_VERSION))
        .build()?;

    let resp = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("Failed to download cloudflared from {url}"))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "cloudflared download failed with HTTP {} from {url}",
            resp.status()
        ));
    }

    let total_bytes = resp.content_length();
    on_progress(0, total_bytes);

    let tmp_path = bin_dir.join(format!("{asset_name}.tmp.{}", std::process::id()));
    let mut file = tokio::fs::File::create(&tmp_path)
        .await
        .with_context(|| format!("Failed to create temp file {}", tmp_path.display()))?;

    let mut downloaded: u64 = 0;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.context("Error reading cloudflared download stream")?;
        file.write_all(&bytes).await?;
        downloaded = downloaded.saturating_add(bytes.len() as u64);
        on_progress(downloaded, total_bytes);
    }
    file.flush().await?;
    drop(file);

    let final_path = cloudflared_bin_path();
    if is_tgz {
        extract_tgz_cloudflared(&tmp_path, &bin_dir, &final_path)?;
        let _ = fs::remove_file(&tmp_path);
    } else {
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&tmp_path, &final_path)
            .with_context(|| format!("Failed to move cloudflared to {}", final_path.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&final_path, fs::Permissions::from_mode(0o755))
            .with_context(|| format!("Failed to chmod 0755 {}", final_path.display()))?;
    }

    Ok(final_path)
}

fn extract_tgz_cloudflared(archive: &Path, bin_dir: &Path, final_path: &Path) -> Result<()> {
    let mut cmd = std::process::Command::new("tar");
    cmd.args(["-xzf"])
        .arg(archive)
        .arg("-C")
        .arg(bin_dir);
    crate::hide_command_window(&mut cmd);
    let output = cmd.output().context("Failed to execute tar for cloudflared.tgz")?;
    if !output.status.success() {
        return Err(anyhow!(
            "Failed to extract cloudflared archive: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    if !final_path.is_file() {
        return Err(anyhow!(
            "Expected cloudflared binary at {} after extraction",
            final_path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_release_assets_for_all_supported_platforms() {
        assert_eq!(
            cloudflared_release_asset("windows", "x86_64").unwrap(),
            ("cloudflared-windows-amd64.exe", false)
        );
        assert_eq!(
            cloudflared_release_asset("macos", "aarch64").unwrap(),
            ("cloudflared-darwin-arm64.tgz", true)
        );
        assert_eq!(
            cloudflared_release_asset("macos", "x86_64").unwrap(),
            ("cloudflared-darwin-amd64.tgz", true)
        );
        assert_eq!(
            cloudflared_release_asset("linux", "x86_64").unwrap(),
            ("cloudflared-linux-amd64", false)
        );
        assert_eq!(
            cloudflared_release_asset("linux", "aarch64").unwrap(),
            ("cloudflared-linux-arm64", false)
        );
    }
}
