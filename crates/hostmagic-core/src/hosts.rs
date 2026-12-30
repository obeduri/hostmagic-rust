use crate::dns::flush_dns_cache;
use anyhow::{Context, Result, anyhow};
use regex::Regex;
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::process::Command;

pub const HOSTMAGIC_SETTINGS_DOMAIN: &str = "hostmagic.settings";

pub fn get_hosts_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
        PathBuf::from(sys_root)
            .join("System32")
            .join("drivers")
            .join("etc")
            .join("hosts")
    }
    #[cfg(not(target_os = "windows"))]
    {
        PathBuf::from("/etc/hosts")
    }
}

pub fn is_elevated() -> bool {
    let hosts_path = get_hosts_path();
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(hosts_path)
        .is_ok()
}

pub fn is_valid_hosts_domain(domain: &str) -> bool {
    let trimmed = domain.trim();
    if trimmed.is_empty() || trimmed.len() > 253 {
        return false;
    }
    if trimmed
        .chars()
        .any(|c| c.is_whitespace() || c == '#' || c.is_control())
    {
        return false;
    }
    trimmed.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

pub fn sanitize_hosts_label(project_name: &str) -> String {
    let cleaned: String = project_name
        .chars()
        .map(|c| {
            if c == '\r' || c == '\n' || c == '#' || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "unnamed".to_string()
    } else {
        collapsed
    }
}

pub fn format_block(project_name: &str, domains: &[String], custom_eol: Option<&str>) -> String {
    let eol = custom_eol.unwrap_or(if cfg!(windows) { "\r\n" } else { "\n" });
    let safe_name = sanitize_hosts_label(project_name);
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for d in domains {
        let trimmed = d.trim();
        if is_valid_hosts_domain(trimmed) && seen.insert(trimmed.to_string()) {
            unique.push(trimmed.to_string());
        }
    }

    let mut lines = Vec::with_capacity(unique.len() + 2);
    lines.push(format!("# BEGIN hostmagic:{safe_name}"));
    for domain in unique {
        lines.push(format!("127.0.0.1  {domain}"));
    }
    lines.push(format!("# END hostmagic:{safe_name}"));
    lines.join(eol)
}

pub fn update_hosts_content(
    current_content: &str,
    project_name: &str,
    domains: &[String],
) -> String {
    let eol = if current_content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let safe_name = sanitize_hosts_label(project_name);
    let new_block = format_block(&safe_name, domains, Some(eol));

    let orphan_re = Regex::new(r"(?m)^[ \t]*:[a-zA-Z0-9_-]+[ \t]*(?:\r?\n|$)").unwrap();
    let cleaned = orphan_re.replace_all(current_content, "").into_owned();

    let escaped = regex::escape(&safe_name);
    let named_re = Regex::new(&format!(
        r"(?s)# BEGIN hostmagic:{escaped}\r?\n.*?# END hostmagic:{escaped}(?:\r?\n)?"
    ))
    .unwrap();
    let legacy_re =
        Regex::new(r"(?s)# BEGIN hostmagic[ \t]*\r?\n.*?# END hostmagic[ \t]*(?:\r?\n)?").unwrap();

    if named_re.is_match(&cleaned) {
        let mut first = true;
        named_re
            .replace_all(&cleaned, |_caps: &regex::Captures| {
                if first {
                    first = false;
                    format!("{new_block}{eol}")
                } else {
                    String::new()
                }
            })
            .into_owned()
    } else if legacy_re.is_match(&cleaned) {
        let mut first = true;
        legacy_re
            .replace_all(&cleaned, |_caps: &regex::Captures| {
                if first {
                    first = false;
                    format!("{new_block}{eol}")
                } else {
                    String::new()
                }
            })
            .into_owned()
    } else {
        let trimmed = cleaned.trim_end_matches(['\r', '\n', ' ', '\t']);
        if trimmed.is_empty() {
            format!("{new_block}{eol}")
        } else {
            format!("{trimmed}{eol}{eol}{new_block}{eol}")
        }
    }
}

pub fn remove_hosts_content(current_content: &str, project_name: Option<&str>) -> String {
    let eol = if current_content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut updated = match project_name {
        None | Some("*") => {
            let re = Regex::new(
                r"(?s)# BEGIN hostmagic(?::[^\r\n]*)?\r?\n.*?# END hostmagic(?::[^\r\n]*)?(?:\r?\n)?",
            )
            .unwrap();
            let step1 = re.replace_all(current_content, "").into_owned();
            let orphan = Regex::new(r"(?m)^[ \t]*:[a-zA-Z0-9_-]+[ \t]*(?:\r?\n|$)").unwrap();
            orphan.replace_all(&step1, "").into_owned()
        }
        Some(name) => {
            let escaped = regex::escape(name);
            let re = Regex::new(&format!(
                r"(?s)# BEGIN hostmagic:{escaped}\r?\n.*?# END hostmagic:{escaped}(?:\r?\n)?"
            ))
            .unwrap();
            let step1 = re.replace_all(current_content, "").into_owned();
            let orphan = Regex::new(&format!(r"(?m)^[ \t]*:{escaped}[ \t]*(?:\r?\n|$)")).unwrap();
            orphan.replace_all(&step1, "").into_owned()
        }
    };

    updated = updated
        .trim_end_matches(['\r', '\n', ' ', '\t'])
        .to_string();
    if updated.is_empty() {
        String::new()
    } else {
        format!("{updated}{eol}")
    }
}

pub fn extract_hostmagic_blocks(content: &str) -> Vec<(String, Vec<String>)> {
    let block_re = Regex::new(
        r"(?ms)^[ \t]*# BEGIN hostmagic:([a-zA-Z0-9._-]+)[ \t]*\r?\n(.*?)^[ \t]*# END hostmagic:[a-zA-Z0-9._-]+",
    )
    .unwrap();
    let mut blocks = Vec::new();
    for caps in block_re.captures_iter(content) {
        let project = caps[1].trim().to_string();
        let body = &caps[2];
        let mut domains = Vec::new();
        for line in body.lines() {
            let without_comment = line.split('#').next().unwrap_or("").trim();
            let mut parts = without_comment.split_whitespace();
            let Some(ip) = parts.next() else {
                continue;
            };
            if ip == "127.0.0.1" || ip == "::1" {
                for dom in parts {
                    if !dom.is_empty() {
                        domains.push(dom.to_string());
                    }
                }
            }
        }
        blocks.push((project, domains));
    }
    blocks
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalHostEntry {
    pub ip: String,
    pub domain: String,
    pub comment: Option<String>,
}

pub fn extract_external_hosts_entries(content: &str) -> Vec<ExternalHostEntry> {
    let mut entries = Vec::new();
    let mut in_hostmagic_block = false;
    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("# BEGIN hostmagic:") {
            in_hostmagic_block = true;
            continue;
        }
        if trimmed.starts_with("# END hostmagic:") {
            in_hostmagic_block = false;
            continue;
        }
        if in_hostmagic_block || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (code_part, comment_part) = match trimmed.split_once('#') {
            Some((a, b)) => (
                a.trim(),
                Some(b.trim().to_string()).filter(|s| !s.is_empty()),
            ),
            None => (trimmed, None),
        };
        let mut parts = code_part.split_whitespace();
        let Some(ip) = parts.next() else {
            continue;
        };
        if !(ip == "127.0.0.1" || ip == "::1" || ip == "0.0.0.0") {
            continue;
        }
        for dom in parts {
            let lower = dom.to_ascii_lowercase();
            if lower == "localhost"
                || lower == "broadcasthost"
                || lower == HOSTMAGIC_SETTINGS_DOMAIN
                || lower.starts_with("ip6-")
                || lower.ends_with(".docker.internal")
            {
                continue;
            }
            entries.push(ExternalHostEntry {
                ip: ip.to_string(),
                domain: dom.to_string(),
                comment: comment_part.clone(),
            });
        }
    }
    entries
}

pub fn read_external_hosts_entries() -> Vec<ExternalHostEntry> {
    let path = get_hosts_path();
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    extract_external_hosts_entries(&content)
}

pub async fn write_hosts(new_content: &str, gui_prompt: bool) -> Result<()> {
    let hosts_path = get_hosts_path();
    let tmp_dir = std::env::temp_dir();

    // Non-fatal backup before edit
    if hosts_path.exists() {
        let backup = tmp_dir.join("hosts.hostmagic.bak");
        let _ = fs::copy(&hosts_path, backup);
    }

    if is_elevated() {
        fs::write(&hosts_path, new_content)
            .with_context(|| format!("Failed to write hosts file at {}", hosts_path.display()))?;
        let _ = flush_dns_cache().await;
        return Ok(());
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let temp_hosts = tmp_dir.join(format!("hostmagic_hosts_{ts}.tmp"));
    fs::write(&temp_hosts, new_content)?;

    let res = write_hosts_elevated(&temp_hosts, &hosts_path, gui_prompt).await;
    let _ = fs::remove_file(&temp_hosts);
    res?;
    let _ = flush_dns_cache().await;
    Ok(())
}

#[cfg(target_os = "windows")]
async fn write_hosts_elevated(
    temp_hosts: &Path,
    hosts_path: &Path,
    _gui_prompt: bool,
) -> Result<()> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let temp_ps1 = std::env::temp_dir().join(format!("hostmagic_update_{ts}.ps1"));

    let src = temp_hosts.to_string_lossy().replace('\'', "''");
    let dst = hosts_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "param()\r\n$ErrorActionPreference = 'Stop'\r\ntry {{\r\n  $src = '{src}'\r\n  $dst = '{dst}'\r\n  if (Test-Path $dst) {{ Set-ItemProperty -Path $dst -Name IsReadOnly -Value $false -ErrorAction SilentlyContinue }}\r\n  Copy-Item -LiteralPath $src -Destination $dst -Force\r\n  exit 0\r\n}} catch {{\r\n  exit 1\r\n}}\r\n"
    );
    fs::write(&temp_ps1, script)?;

    let ps1_esc = temp_ps1.to_string_lossy().replace('\'', "''");
    let ps_cmd = format!(
        "try {{ $proc = Start-Process powershell.exe -WindowStyle Hidden -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', '{ps1_esc}') -Verb RunAs -Wait -PassThru; exit $proc.ExitCode }} catch {{ exit 1223 }}"
    );

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        &ps_cmd,
    ]);
    crate::hide_tokio_command_window(&mut cmd);

    let output = cmd.output().await;
    let _ = fs::remove_file(&temp_ps1);

    let output = output.context("Failed to launch PowerShell for UAC elevation")?;
    let code = output.status.code().unwrap_or(1);
    if code == 1223 {
        return Err(anyhow!("Windows UAC elevation was declined by the user."));
    }
    if code != 0 {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!(
            "Windows UAC elevation failed with exit code {code}. {stderr}"
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
async fn write_hosts_elevated(
    temp_hosts: &Path,
    hosts_path: &Path,
    gui_prompt: bool,
) -> Result<()> {
    let src = temp_hosts.to_string_lossy();
    let dst = hosts_path.to_string_lossy();
    if gui_prompt {
        let shell_cmd = format!(
            "cp '{}' '{}' && chmod 644 '{}' && dscacheutil -flushcache && (killall -HUP mDNSResponder || true)",
            src.replace('\'', "'\\''"),
            dst.replace('\'', "'\\''"),
            dst.replace('\'', "'\\''")
        );
        let apple_script = format!(
            "do shell script \"{}\" with administrator privileges",
            shell_cmd.replace('\\', "\\\\").replace('"', "\\\"")
        );
        let status = Command::new("osascript")
            .args(["-e", &apple_script])
            .status()
            .await
            .context("Failed to launch macOS authorization dialog")?;
        if !status.success() {
            return Err(anyhow!(
                "macOS administrator authorization failed or was cancelled."
            ));
        }
        return Ok(());
    }

    let status = Command::new("sudo")
        .args(["cp", src.as_ref(), dst.as_ref()])
        .status()
        .await
        .context("Failed to execute sudo cp")?;
    if !status.success() {
        return Err(anyhow!("sudo cp to /etc/hosts failed"));
    }
    let _ = Command::new("sudo")
        .args(["chmod", "644", dst.as_ref()])
        .status()
        .await;
    Ok(())
}

#[cfg(target_os = "linux")]
async fn write_hosts_elevated(
    temp_hosts: &Path,
    hosts_path: &Path,
    gui_prompt: bool,
) -> Result<()> {
    let src = temp_hosts.to_string_lossy();
    let dst = hosts_path.to_string_lossy();
    if gui_prompt {
        let shell_cmd = format!(
            "cp '{}' '{}' && chmod 644 '{}' && (resolvectl flush-caches || systemd-resolve --flush-caches || true)",
            src.replace('\'', "'\\''"),
            dst.replace('\'', "'\\''"),
            dst.replace('\'', "'\\''")
        );
        if let Ok(status) = Command::new("pkexec")
            .args(["sh", "-c", &shell_cmd])
            .status()
            .await
        {
            if status.success() {
                return Ok(());
            }
            if status.code() == Some(126) || status.code() == Some(127) {
                // Cancelled by user or pkexec unavailable; try sudo only if not explicitly dismissed
                if status.code() == Some(126) {
                    return Err(anyhow!("Polkit elevation was dismissed by the user."));
                }
            }
        }
    }

    let status = Command::new("sudo")
        .args(["cp", src.as_ref(), dst.as_ref()])
        .status()
        .await
        .context("Failed to run sudo cp")?;
    if !status.success() {
        return Err(anyhow!("Elevated write to /etc/hosts failed"));
    }
    let _ = Command::new("sudo")
        .args(["chmod", "644", dst.as_ref()])
        .status()
        .await;
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
async fn write_hosts_elevated(
    _temp_hosts: &Path,
    _hosts_path: &Path,
    _gui_prompt: bool,
) -> Result<()> {
    Err(anyhow!("Unsupported operating system for hosts elevation"))
}

pub async fn sync_hosts_block(
    project_name: &str,
    domains: &[String],
    gui_prompt: bool,
) -> Result<()> {
    let hosts_path = get_hosts_path();
    let current = if hosts_path.exists() {
        fs::read_to_string(&hosts_path).unwrap_or_default()
    } else {
        String::new()
    };

    let with_system = if !current.contains(HOSTMAGIC_SETTINGS_DOMAIN) {
        update_hosts_content(&current, "system", &[HOSTMAGIC_SETTINGS_DOMAIN.to_string()])
    } else {
        current
    };

    let updated = update_hosts_content(&with_system, project_name, domains);
    if updated != with_system
        || !hosts_path.exists()
        || !with_system.contains(HOSTMAGIC_SETTINGS_DOMAIN)
    {
        write_hosts(&updated, gui_prompt).await?;
    }
    Ok(())
}

pub async fn ensure_system_hosts_entry(gui_prompt: bool) -> Result<()> {
    let hosts_path = get_hosts_path();
    let current = if hosts_path.exists() {
        fs::read_to_string(&hosts_path).unwrap_or_default()
    } else {
        String::new()
    };

    if !current.contains(HOSTMAGIC_SETTINGS_DOMAIN) {
        let updated =
            update_hosts_content(&current, "system", &[HOSTMAGIC_SETTINGS_DOMAIN.to_string()]);
        write_hosts(&updated, gui_prompt).await?;
    }
    Ok(())
}

pub async fn clear_hosts_block(project_name: Option<&str>, gui_prompt: bool) -> Result<()> {
    let hosts_path = get_hosts_path();
    if !hosts_path.exists() {
        return Ok(());
    }
    let current = fs::read_to_string(&hosts_path)?;
    let updated = remove_hosts_content(&current, project_name);
    if updated != current {
        write_hosts(&updated, gui_prompt).await?;
    }
    Ok(())
}

pub fn open_hosts_file(
    editor: Option<&str>,
    custom_path: Option<&Path>,
) -> Result<(PathBuf, String)> {
    let hosts_path = custom_path
        .map(PathBuf::from)
        .unwrap_or_else(get_hosts_path);

    if !hosts_path.exists() {
        return Err(anyhow!(
            "Hosts file does not exist at {}",
            hosts_path.display()
        ));
    }

    let preferred = editor
        .map(str::to_string)
        .or_else(|| std::env::var("VISUAL").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("EDITOR").ok().filter(|s| !s.is_empty()));

    if let Some(ed) = preferred {
        let base = Path::new(&ed)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&ed)
            .to_ascii_lowercase();
        let is_terminal = matches!(
            base.trim_end_matches(".exe"),
            "nano" | "vim" | "vi" | "emacs" | "nvim" | "micro" | "pico" | "hx" | "helix"
        );
        if is_terminal {
            StdCommand::new(&ed)
                .arg(&hosts_path)
                .status()
                .with_context(|| format!("Failed to launch terminal editor {ed}"))?;
        } else {
            StdCommand::new(&ed)
                .arg(&hosts_path)
                .spawn()
                .with_context(|| format!("Failed to launch editor {ed}"))?;
        }
        return Ok((hosts_path, ed));
    }

    #[cfg(target_os = "windows")]
    {
        let notepad = std::env::var("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32").join("notepad.exe"))
            .unwrap_or_else(|_| PathBuf::from("notepad.exe"));
        StdCommand::new(notepad)
            .arg(&hosts_path)
            .spawn()
            .context("Failed to launch Notepad")?;
        Ok((hosts_path, "Notepad".to_string()))
    }

    #[cfg(target_os = "macos")]
    {
        StdCommand::new("open")
            .args(["-t"])
            .arg(&hosts_path)
            .spawn()
            .context("Failed to launch default TextEdit opener")?;
        Ok((hosts_path, "Default Text Editor".to_string()))
    }

    #[cfg(target_os = "linux")]
    {
        let has_display =
            std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok();
        if has_display && StdCommand::new("xdg-open").arg(&hosts_path).spawn().is_ok() {
            return Ok((hosts_path, "xdg-open".to_string()));
        }
        for ed in ["nano", "vim", "vi"] {
            if let Ok(status) = StdCommand::new(ed).arg(&hosts_path).status()
                && status.success()
            {
                return Ok((hosts_path, ed.to_string()));
            }
        }
        Err(anyhow!(
            "Unable to determine default text editor for {}. Specify --editor or set $EDITOR.",
            hosts_path.display()
        ))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        open::that(&hosts_path)?;
        Ok((hosts_path, "system".to_string()))
    }
}
