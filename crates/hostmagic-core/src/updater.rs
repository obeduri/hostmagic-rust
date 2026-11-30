use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const GITHUB_REPO: &str = "obeduri/hostmagic-rust";

/// Returns the GitHub Releases API endpoint used to check for new versions.
pub fn latest_release_api_url() -> String {
    format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

/// Parses a tag/version string (`v1.2.0`, `1.2.3-rc.1`, etc.) into [`SemVer`].
pub fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next()?.trim();
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, (!p.is_empty()).then(|| p.to_string())),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut a_it = a.split('.');
    let mut b_it = b.split('.');
    loop {
        match (a_it.next(), b_it.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_pre(a, b),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Returns `true` when `candidate_tag` represents a strictly newer version than `current_version`.
pub fn is_newer_version(candidate_tag: &str, current_version: &str) -> bool {
    match (parse_semver(candidate_tag), parse_semver(current_version)) {
        (Some(cand), Some(curr)) => cand > curr,
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReleaseAssetInfo {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubReleaseResponse {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAssetInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateInstallKind {
    WindowsInnoSetup,
    MacOsDmg,
    LinuxDeb,
    ManualDownload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub notes: String,
    pub asset: ReleaseAssetInfo,
    pub checksum_asset_url: Option<String>,
    pub install_kind: UpdateInstallKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate,
    UpdateAvailable(AvailableUpdate),
}

fn has_safe_filename(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.contains('\\') && !name.contains("..")
}

/// Validates that a release or asset URL uses HTTPS (or local loopback HTTP during tests).
pub fn is_safe_release_url(raw: &str, allow_local_http: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") {
        return true;
    }
    if allow_local_http
        && (trimmed.starts_with("http://127.0.0.1:")
            || trimmed.starts_with("http://localhost:")
            || trimmed.starts_with("http://127.0.0.1/")
            || trimmed.starts_with("http://localhost/"))
    {
        return true;
    }
    false
}

/// Selects the matching release asset and install strategy for the target OS/arch.
pub fn select_platform_update_asset<'a>(
    assets: &'a [ReleaseAssetInfo],
    target_os: &str,
    target_arch: &str,
    exe_path: Option<&Path>,
) -> Option<(&'a ReleaseAssetInfo, UpdateInstallKind)> {
    let find_ci = |pred: &dyn Fn(&str) -> bool| -> Option<&'a ReleaseAssetInfo> {
        assets
            .iter()
            .find(|a| has_safe_filename(&a.name) && pred(&a.name.to_ascii_lowercase()))
    };

    match target_os {
        "windows" => {
            if let Some(setup) = find_ci(&|n| n.ends_with("-windows-x64-setup.exe")) {
                return Some((setup, UpdateInstallKind::WindowsInnoSetup));
            }
            if let Some(zip) =
                find_ci(&|n| n.ends_with("-windows-x86_64.zip") || n.ends_with("-windows-x64.zip"))
            {
                return Some((zip, UpdateInstallKind::ManualDownload));
            }
            None
        }
        "macos" => {
            let dmg = find_ci(&|n| n.ends_with("-macos-universal.dmg"))
                .or_else(|| find_ci(&|n| n.ends_with(".dmg")));
            if let Some(dmg_asset) = dmg {
                let in_app_bundle = exe_path.is_some_and(|p| {
                    let s = p.to_string_lossy();
                    s.contains(".app/Contents/MacOS")
                });
                let kind = if in_app_bundle {
                    UpdateInstallKind::MacOsDmg
                } else {
                    UpdateInstallKind::ManualDownload
                };
                return Some((dmg_asset, kind));
            }
            find_ci(&|n| n.ends_with("-macos-universal-cli.tar.gz"))
                .map(|a| (a, UpdateInstallKind::ManualDownload))
        }
        "linux" => {
            let deb_arch = match target_arch {
                "aarch64" => "arm64",
                _ => "amd64",
            };
            let deb_suffix = format!("_{deb_arch}.deb");
            let system_installed = exe_path.is_some_and(|p| {
                let s = p.to_string_lossy();
                s.starts_with("/usr/bin/") || s.starts_with("/usr/local/bin/")
            });
            if system_installed && let Some(deb) = find_ci(&|n| n.ends_with(&deb_suffix)) {
                return Some((deb, UpdateInstallKind::LinuxDeb));
            }
            let tar_suffix = format!("-linux-{target_arch}.tar.gz");
            if let Some(tar) = find_ci(&|n| n.ends_with(&tar_suffix))
                .or_else(|| find_ci(&|n| n.contains("-linux-") && n.ends_with(".tar.gz")))
            {
                return Some((tar, UpdateInstallKind::ManualDownload));
            }
            find_ci(&|n| n.ends_with(&deb_suffix)).map(|a| (a, UpdateInstallKind::ManualDownload))
        }
        _ => None,
    }
}

/// Parses a `SHA256SUMS.txt` file and returns the expected lowercase 64-char hex digest for `filename`.
pub fn parse_sha256_sums(content: &str, filename: &str) -> Option<String> {
    let target = filename.trim_start_matches("./");
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let digest = parts.next()?.trim();
        let rest = parts
            .next()?
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
        if digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
            && rest.eq_ignore_ascii_case(target)
        {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

/// Computes the lowercase hex SHA-256 digest of a file on disk using buffered reads.
pub fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format_hex_digest(&hasher.finalize()))
}

fn format_hex_digest(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn build_http_client(timeout: Duration) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("Hostmagic/{}", crate::HOSTMAGIC_VERSION))
        .timeout(timeout)
        .build()
        .context("Failed to initialize HTTP client")
}

/// Checks GitHub Releases for a newer version matching the running platform.
pub async fn check_for_updates(current_version: &str) -> Result<UpdateCheckOutcome> {
    check_for_updates_from_url(&latest_release_api_url(), current_version, false).await
}

/// Checks a specified release metadata endpoint (used cleanly in tests with mock HTTP servers).
pub async fn check_for_updates_from_url(
    api_url: &str,
    current_version: &str,
    allow_local_http: bool,
) -> Result<UpdateCheckOutcome> {
    if !is_safe_release_url(api_url, allow_local_http) {
        return Err(anyhow!("Refusing insecure release API URL: {api_url}"));
    }

    let client = build_http_client(Duration::from_secs(12))?;
    let resp = client
        .get(api_url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("Failed to query release server")?;

    if !resp.status().is_success() {
        return Err(anyhow!("Release server returned HTTP {}", resp.status()));
    }

    let rel: GithubReleaseResponse = resp
        .json()
        .await
        .context("Failed to parse release metadata JSON")?;

    if rel.draft || rel.prerelease || !is_newer_version(&rel.tag_name, current_version) {
        return Ok(UpdateCheckOutcome::UpToDate);
    }

    let exe_path = std::env::current_exe().ok();
    let Some((asset, install_kind)) = select_platform_update_asset(
        &rel.assets,
        std::env::consts::OS,
        std::env::consts::ARCH,
        exe_path.as_deref(),
    ) else {
        return Err(anyhow!(
            "No compatible release installer found for {}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
    };

    if !is_safe_release_url(&asset.browser_download_url, allow_local_http) {
        return Err(anyhow!(
            "Refusing insecure asset download URL: {}",
            asset.browser_download_url
        ));
    }

    let checksum_asset_url = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone())
        .filter(|u| is_safe_release_url(u, allow_local_http));

    let clean_ver = rel
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    Ok(UpdateCheckOutcome::UpdateAvailable(AvailableUpdate {
        version: clean_ver,
        tag_name: rel.tag_name,
        html_url: rel.html_url,
        notes: rel.body.unwrap_or_default().trim().to_string(),
        asset: asset.clone(),
        checksum_asset_url,
        install_kind,
    }))
}

fn cleanup_stale_updates(updates_dir: &Path, keep_filename: &str) {
    let Ok(entries) = fs::read_dir(updates_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if name_s != keep_filename && entry.path().is_file() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Streams the selected release asset into `updates_dir`, verifies its SHA-256 digest
/// against `SHA256SUMS.txt` when provided, and returns the final file path.
pub async fn download_and_verify_update<F>(
    update: &AvailableUpdate,
    updates_dir: &Path,
    allow_local_http: bool,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>),
{
    if !has_safe_filename(&update.asset.name) {
        return Err(anyhow!(
            "Unsafe release asset filename: {}",
            update.asset.name
        ));
    }
    if !is_safe_release_url(&update.asset.browser_download_url, allow_local_http) {
        return Err(anyhow!("Refusing insecure asset URL"));
    }

    fs::create_dir_all(updates_dir)?;
    cleanup_stale_updates(updates_dir, &update.asset.name);

    let client = build_http_client(Duration::from_secs(180))?;

    // Verify expected checksum manifest up front when published alongside the release.
    let expected_sha = if let Some(ref sums_url) = update.checksum_asset_url {
        if !is_safe_release_url(sums_url, allow_local_http) {
            return Err(anyhow!("Refusing insecure checksum URL"));
        }
        let sums_resp = client
            .get(sums_url)
            .send()
            .await
            .context("Failed to download SHA256SUMS.txt")?;
        if !sums_resp.status().is_success() {
            return Err(anyhow!(
                "Failed to fetch SHA256SUMS.txt (HTTP {})",
                sums_resp.status()
            ));
        }
        let sums_txt = sums_resp.text().await?;
        let digest = parse_sha256_sums(&sums_txt, &update.asset.name).ok_or_else(|| {
            anyhow!(
                "SHA256SUMS.txt did not contain an entry for {}",
                update.asset.name
            )
        })?;
        Some(digest)
    } else {
        None
    };

    let final_path = updates_dir.join(&update.asset.name);
    let part_path = updates_dir.join(format!("{}.part", update.asset.name));

    let mut resp = client
        .get(&update.asset.browser_download_url)
        .send()
        .await
        .context("Failed to start update download")?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Update download failed with HTTP {}",
            resp.status()
        ));
    }

    let total_bytes = resp
        .content_length()
        .or_else(|| (update.asset.size > 0).then_some(update.asset.size));
    on_progress(0, total_bytes);

    let mut file = File::create(&part_path)?;
    let mut downloaded: u64 = 0;
    let mut hasher = Sha256::new();

    while let Some(chunk) = resp.chunk().await.context("Download interrupted")? {
        if let Err(err) = file.write_all(&chunk) {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err(err.into());
        }
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total_bytes);
    }
    file.flush()?;
    drop(file);

    if let Some(expected) = expected_sha {
        let actual = format_hex_digest(&hasher.finalize());
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = fs::remove_file(&part_path);
            return Err(anyhow!(
                "Checksum mismatch for {}: expected {expected}, got {actual}",
                update.asset.name
            ));
        }
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)?;
    Ok(final_path)
}

/// Launches the downloaded and verified platform installer detached so the running app
/// can exit immediately and let the installer replace binaries and relaunch Hostmagic.
pub fn launch_verified_installer(
    artifact_path: &Path,
    kind: UpdateInstallKind,
    release_html_url: &str,
) -> Result<()> {
    match kind {
        UpdateInstallKind::WindowsInnoSetup => {
            Command::new(artifact_path)
                .args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTARTAPPLICATIONS"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .with_context(|| {
                    format!("Failed to start installer {}", artifact_path.display())
                })?;
            Ok(())
        }
        UpdateInstallKind::MacOsDmg => {
            #[cfg(target_os = "macos")]
            {
                let dmg = artifact_path.to_string_lossy().replace('\'', "'\\''");
                let script = format!(
                    "sleep 1; MNT=$(mktemp -d /tmp/hm-upd.XXXXXX); \
                     if hdiutil attach '{dmg}' -nobrowse -readonly -mountpoint \"$MNT\" >/dev/null 2>&1; then \
                       if [ -w /Applications ]; then \
                         rm -rf /Applications/Hostmagic.app && ditto \"$MNT/Hostmagic.app\" /Applications/Hostmagic.app; \
                       else \
                         osascript -e \"do shell script \\\"rm -rf /Applications/Hostmagic.app && ditto '$MNT/Hostmagic.app' /Applications/Hostmagic.app\\\" with administrator privileges\"; \
                       fi; \
                       hdiutil detach \"$MNT\" >/dev/null 2>&1 || true; \
                       xattr -cr /Applications/Hostmagic.app >/dev/null 2>&1 || true; \
                       open -n /Applications/Hostmagic.app >/dev/null 2>&1 || true; \
                     fi; \
                     rmdir \"$MNT\" >/dev/null 2>&1 || true"
                );
                Command::new("/bin/sh")
                    .args(["-c", &script])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .context("Failed to launch macOS DMG updater")?;
                Ok(())
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = artifact_path;
                let _ = open::that(release_html_url);
                Ok(())
            }
        }
        UpdateInstallKind::LinuxDeb => {
            #[cfg(target_os = "linux")]
            {
                let deb = artifact_path.to_string_lossy().replace('\'', "'\\''");
                let script = format!(
                    "sleep 1; pkexec sh -c \"apt-get install -y '{deb}' || dpkg -i '{deb}'\" && nohup hostmagic-app >/dev/null 2>&1 &"
                );
                Command::new("/bin/sh")
                    .args(["-c", &script])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .context("Failed to launch Linux .deb updater")?;
                Ok(())
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = artifact_path;
                let _ = open::that(release_html_url);
                Ok(())
            }
        }
        UpdateInstallKind::ManualDownload => {
            if let Some(parent) = artifact_path.parent() {
                open::that(parent)?;
            } else if !release_html_url.is_empty() {
                open::that(release_html_url)?;
            }
            Ok(())
        }
    }
}
