use tokio::process::Command;

#[cfg(windows)]
fn hide_window(cmd: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_window(_cmd: &mut Command) {}

/// Flushes the OS DNS resolver cache so newly written `hosts` domains resolve immediately.
pub async fn flush_dns_cache() -> bool {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("ipconfig");
        cmd.arg("/flushdns");
        hide_window(&mut cmd);
        matches!(cmd.status().await, Ok(s) if s.success())
    }

    #[cfg(target_os = "macos")]
    {
        let mut dsc = Command::new("dscacheutil");
        dsc.arg("-flushcache");
        let ok = matches!(dsc.status().await, Ok(s) if s.success());
        let _ = Command::new("killall")
            .args(["-HUP", "mDNSResponder"])
            .status()
            .await;
        return ok;
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(s) = Command::new("resolvectl")
            .arg("flush-caches")
            .status()
            .await
            && s.success()
        {
            return true;
        }
        if let Ok(s) = Command::new("systemd-resolve")
            .arg("--flush-caches")
            .status()
            .await
            && s.success()
        {
            return true;
        }
        return false;
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        false
    }
}
