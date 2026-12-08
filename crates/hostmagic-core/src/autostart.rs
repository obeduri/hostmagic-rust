use crate::registry::get_registry_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartStatus {
    pub enabled: bool,
    pub platform: String,
    pub command: Option<String>,
    pub error: Option<String>,
}

fn find_sibling_binary(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidate = if cfg!(windows) {
        dir.join(format!("{name}.exe"))
    } else {
        dir.join(name)
    };
    if candidate.exists() {
        return Some(candidate);
    }
    None
}

fn discover_app_and_cli_binaries() -> (Option<PathBuf>, Option<PathBuf>) {
    #[allow(unused_mut)]
    let mut app = find_sibling_binary("hostmagic-app");
    if app.is_none() {
        #[cfg(target_os = "windows")]
        {
            for var in ["LOCALAPPDATA", "ProgramFiles", "ProgramW6432"] {
                if let Ok(base) = std::env::var(var) {
                    let candidate = PathBuf::from(&base)
                        .join("Programs")
                        .join("Hostmagic")
                        .join("hostmagic-app.exe");
                    if candidate.is_file() {
                        app = Some(candidate);
                        break;
                    }
                    if var != "LOCALAPPDATA" {
                        let direct = PathBuf::from(&base)
                            .join("Hostmagic")
                            .join("hostmagic-app.exe");
                        if direct.is_file() {
                            app = Some(direct);
                            break;
                        }
                    }
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let mac_app = PathBuf::from("/Applications/Hostmagic.app/Contents/MacOS/hostmagic-app");
            if mac_app.exists() {
                app = Some(mac_app);
            }
        }
        #[cfg(target_os = "linux")]
        {
            for p in ["/usr/bin/hostmagic-app", "/usr/local/bin/hostmagic-app"] {
                let pb = PathBuf::from(p);
                if pb.exists() {
                    app = Some(pb);
                    break;
                }
            }
        }
    }

    let cli = find_sibling_binary("hostmagic").or_else(|| find_sibling_binary("hm"));
    (app, cli)
}

pub fn resolve_autostart_command(app_exe: Option<&Path>, cli_exe: Option<&Path>) -> Vec<String> {
    if let Some(app) = app_exe {
        return vec![app.to_string_lossy().to_string(), "--minimized".to_string()];
    }
    if let Some(cli) = cli_exe {
        return vec![cli.to_string_lossy().to_string(), "start".to_string()];
    }
    vec!["hostmagic".to_string(), "start".to_string()]
}

pub fn format_macos_plist(program_args: &[String], log_dir: &Path) -> String {
    let args_xml = program_args
        .iter()
        .map(|a| format!("        <string>{a}</string>"))
        .collect::<Vec<_>>()
        .join("\n");
    let out_log = log_dir.join("autostart.log");
    let err_log = log_dir.join("autostart.err");

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.hostmagic.gateway</string>
    <key>ProgramArguments</key>
    <array>
{args_xml}
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
    <key>StandardOutPath</key>
    <string>{}</string>
    <key>StandardErrorPath</key>
    <string>{}</string>
</dict>
</plist>
"#,
        out_log.display(),
        err_log.display()
    )
}

pub fn format_linux_desktop_entry(exec_line: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nExec={exec_line}\nHidden=false\nNoDisplay=false\nX-GNOME-Autostart-enabled=true\nName=Hostmagic Gateway\nComment=Start Hostmagic Gateway on OS login\nTerminal=false\n"
    )
}

fn current_platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        std::env::consts::OS
    }
}

/// Queries `HKCU\<subkey>\<value_name>` in-process via the Win32 Registry API
/// so periodic status polling never spawns `reg.exe` or flashes console windows.
#[cfg(target_os = "windows")]
pub fn windows_hkcu_value_exists(subkey: &str, value_name: &str) -> bool {
    crate::win_reg_value_exists(crate::WinRegRoot::CurrentUser, subkey, value_name)
}

#[cfg(target_os = "windows")]
const WINDOWS_RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const WINDOWS_STARTUP_APPROVED_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Returns `true` when Windows Task Manager / Settings Startup Apps marks `bytes` as disabled
/// (odd first byte such as `0x03`, vs `0x02` for enabled).
pub fn is_windows_startup_approved_disabled(bytes: &[u8]) -> bool {
    bytes.first().is_some_and(|b| b & 0x01 == 1)
}

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        if !windows_hkcu_value_exists(WINDOWS_RUN_SUBKEY, "Hostmagic") {
            return false;
        }
        if let Some(bytes) = crate::win_reg_read_binary(
            crate::WinRegRoot::CurrentUser,
            WINDOWS_STARTUP_APPROVED_SUBKEY,
            "Hostmagic",
        ) && is_windows_startup_approved_disabled(&bytes)
        {
            return false;
        }
        true
    }

    #[cfg(target_os = "macos")]
    {
        let home = dirs::home_dir().unwrap_or_default();
        home.join("Library/LaunchAgents/com.hostmagic.gateway.plist")
            .exists()
    }

    #[cfg(target_os = "linux")]
    {
        let home = dirs::home_dir().unwrap_or_default();
        home.join(".config/autostart/hostmagic.desktop").exists()
            || home.join(".config/systemd/user/hostmagic.service").exists()
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

pub fn enable_autostart() -> Result<(), String> {
    let reg_dir = get_registry_dir();
    fs::create_dir_all(&reg_dir).map_err(|e| e.to_string())?;
    let (app, cli) = discover_app_and_cli_binaries();
    let args = resolve_autostart_command(app.as_deref(), cli.as_deref());

    #[cfg(target_os = "windows")]
    {
        // Remove legacy Node VBS script if present
        let vbs = reg_dir.join("autostart.vbs");
        if vbs.exists() {
            let _ = fs::remove_file(&vbs);
        }

        let reg_value = if app.is_some() {
            // hostmagic-app uses windows_subsystem = "windows", so direct execution shows zero console
            format!("\"{}\" {}", args[0], args[1..].join(" "))
        } else {
            // CLI-only fallback: hide console via powershell WindowStyle Hidden
            let (ps_bin, _) = crate::process::find_windows_powershell(None);
            let cli_cmd = format!(
                "& '{}' {}",
                args[0].replace('\'', "''"),
                args[1..].join(" ")
            );
            format!(
                "\"{}\" -NoProfile -WindowStyle Hidden -Command \"{}\"",
                ps_bin.display(),
                cli_cmd.replace('"', "\\\"")
            )
        };

        let mut reg_cmd = Command::new("reg");
        reg_cmd.args([
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "Hostmagic",
            "/t",
            "REG_SZ",
            "/d",
            &reg_value,
            "/f",
        ]);
        crate::hide_command_window(&mut reg_cmd);
        let status = reg_cmd.status().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("Failed to register HKCU Run entry".to_string());
        }

        // If Windows Task Manager previously disabled Hostmagic in StartupApproved\Run,
        // re-approve it so Windows actually launches it at sign-in.
        if let Some(bytes) = crate::win_reg_read_binary(
            crate::WinRegRoot::CurrentUser,
            WINDOWS_STARTUP_APPROVED_SUBKEY,
            "Hostmagic",
        ) && is_windows_startup_approved_disabled(&bytes)
        {
            let mut approve_cmd = Command::new("reg");
            approve_cmd.args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
                "/v",
                "Hostmagic",
                "/t",
                "REG_BINARY",
                "/d",
                "020000000000000000000000",
                "/f",
            ]);
            crate::hide_command_window(&mut approve_cmd);
            let _ = approve_cmd.status();
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let home = dirs::home_dir().ok_or_else(|| "Unable to locate home dir".to_string())?;
        let agents_dir = home.join("Library/LaunchAgents");
        fs::create_dir_all(&agents_dir).map_err(|e| e.to_string())?;
        let plist_path = agents_dir.join("com.hostmagic.gateway.plist");
        let plist = format_macos_plist(&args, &reg_dir);
        fs::write(&plist_path, plist).map_err(|e| e.to_string())?;
        let _ = Command::new("launchctl")
            .arg("load")
            .arg("-w")
            .arg(&plist_path)
            .status();
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let home = dirs::home_dir().ok_or_else(|| "Unable to locate home dir".to_string())?;
        let autostart_dir = home.join(".config/autostart");
        fs::create_dir_all(&autostart_dir).map_err(|e| e.to_string())?;
        let exec_line = args
            .iter()
            .enumerate()
            .map(|(i, part)| {
                if i == 0 {
                    format!("\"{part}\"")
                } else {
                    part.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let desktop = format_linux_desktop_entry(&exec_line);
        fs::write(autostart_dir.join("hostmagic.desktop"), desktop).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("Unsupported platform".to_string())
    }
}

pub fn disable_autostart() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let reg_dir = get_registry_dir();
        let mut reg_cmd = Command::new("reg");
        reg_cmd.args([
            "delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "Hostmagic",
            "/f",
        ]);
        crate::hide_command_window(&mut reg_cmd);
        let _ = reg_cmd.status();
        let vbs = reg_dir.join("autostart.vbs");
        if vbs.exists() {
            let _ = fs::remove_file(vbs);
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let home = dirs::home_dir().ok_or_else(|| "Unable to locate home dir".to_string())?;
        let plist_path = home.join("Library/LaunchAgents/com.hostmagic.gateway.plist");
        if plist_path.exists() {
            let _ = Command::new("launchctl")
                .arg("unload")
                .arg(&plist_path)
                .status();
            let _ = fs::remove_file(plist_path);
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let home = dirs::home_dir().ok_or_else(|| "Unable to locate home dir".to_string())?;
        let desktop_path = home.join(".config/autostart/hostmagic.desktop");
        if desktop_path.exists() {
            let _ = fs::remove_file(desktop_path);
        }
        Ok(())
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("Unsupported platform".to_string())
    }
}

pub fn get_autostart_status() -> AutostartStatus {
    let (app, cli) = discover_app_and_cli_binaries();
    let args = resolve_autostart_command(app.as_deref(), cli.as_deref());
    AutostartStatus {
        enabled: is_autostart_enabled(),
        platform: current_platform_name().to_string(),
        command: Some(args.join(" ")),
        error: None,
    }
}
