#[allow(unused_imports)]
use anyhow::{Context, Result, anyhow};
use std::net::TcpListener;
use std::path::Path;
#[allow(unused_imports)]
use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Port80Capability {
    DirectBindSupported,
    NeedsSetup { reason: String, is_appimage: bool },
}

pub fn is_running_in_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some()
}

pub fn inspect_port80_capability(port: u16) -> Port80Capability {
    if port >= 1024 || cfg!(target_os = "windows") {
        return Port80Capability::DirectBindSupported;
    }

    // Probe binding port; if PermissionDenied, OS setup is required.
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => {
            drop(l);
            Port80Capability::DirectBindSupported
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if is_running_in_appimage() {
                Port80Capability::NeedsSetup {
                    reason: format!(
                        "Port {port} requires privileges; AppImage mounts cannot retain setcap. Use port 8080 or install the .deb package."
                    ),
                    is_appimage: true,
                }
            } else {
                Port80Capability::NeedsSetup {
                    reason: format!(
                        "Binding privileged port {port} requires administrator setup on {}.",
                        std::env::consts::OS
                    ),
                    is_appimage: false,
                }
            }
        }
        Err(_) => Port80Capability::DirectBindSupported,
    }
}

pub async fn setup_linux_setcap(exe_path: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        if is_running_in_appimage() {
            return Err(anyhow!(
                "Cannot apply persistent setcap inside an AppImage FUSE mount. Install the .deb package or use port 8080."
            ));
        }
        let exe_str = exe_path.to_string_lossy();
        let status = Command::new("pkexec")
            .args(["setcap", "cap_net_bind_service=+ep", exe_str.as_ref()])
            .status()
            .await
            .context("Failed to execute pkexec setcap")?;
        if !status.success() {
            return Err(anyhow!(
                "Granting cap_net_bind_service via pkexec failed or was cancelled."
            ));
        }
        return Ok(());
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = exe_path;
        Ok(())
    }
}

pub async fn enable_macos_pfctl_redirect(internal_port: u16) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let rule = format!(
            "rdr pass on lo0 inet proto tcp from any to 127.0.0.1 port 80 -> 127.0.0.1 port {internal_port}\n"
        );
        let tmp_rule = std::env::temp_dir().join("hostmagic_pf.conf");
        std::fs::write(&tmp_rule, rule)?;
        let script = format!(
            "do shell script \"pfctl -a com.hostmagic -f '{}' && (pfctl -e || true)\" with administrator privileges",
            tmp_rule.to_string_lossy().replace('"', "\\\"")
        );
        let status = Command::new("osascript")
            .args(["-e", &script])
            .status()
            .await
            .context("Failed to invoke osascript for pfctl")?;
        let _ = std::fs::remove_file(&tmp_rule);
        if !status.success() {
            return Err(anyhow!(
                "macOS port 80 pfctl activation cancelled or failed."
            ));
        }
        return Ok(());
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = internal_port;
        Ok(())
    }
}

pub async fn disable_macos_pfctl_redirect(gui_prompt: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        if gui_prompt {
            let script = "do shell script \"pfctl -a com.hostmagic -F all || true\" with administrator privileges";
            let _ = Command::new("osascript")
                .args(["-e", script])
                .status()
                .await;
        } else {
            let _ = Command::new("pfctl")
                .args(["-a", "com.hostmagic", "-F", "all"])
                .status()
                .await;
        }
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = gui_prompt;
        Ok(())
    }
}
