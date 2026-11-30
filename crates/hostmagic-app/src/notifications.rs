#[cfg(any(target_os = "windows", target_os = "linux"))]
use hostmagic_core::registry::get_registry_dir;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::fs;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::path::PathBuf;
use std::sync::{OnceLock, mpsc};

#[cfg(any(target_os = "windows", target_os = "linux"))]
const LOGO_PNG_BYTES: &[u8] = include_bytes!("../../../assets/icons/hostmagic.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Success,
    Info,
    Warn,
    Error,
}

pub fn format_notification_parts(
    kind: NotificationKind,
    message: &str,
) -> (Option<&'static str>, String) {
    let clean = message.trim();
    let heading = match kind {
        NotificationKind::Success | NotificationKind::Info => None,
        NotificationKind::Warn => Some("Warning"),
        NotificationKind::Error => Some("Error"),
    };
    (heading, clean.to_string())
}

pub fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn build_windows_toast_xml(
    kind: NotificationKind,
    message: &str,
    icon_uri: Option<&str>,
) -> String {
    let (heading, body) = format_notification_parts(kind, message);
    let mut inner = String::new();
    if let Some(uri) = icon_uri {
        inner.push_str(&format!(
            "<image placement=\"appLogoOverride\" src=\"{}\"/>",
            xml_escape(uri)
        ));
    }
    if let Some(h) = heading {
        inner.push_str(&format!("<text>{}</text>", xml_escape(h)));
    }
    inner.push_str(&format!("<text>{}</text>", xml_escape(&body)));
    format!("<toast><visual><binding template=\"ToastGeneric\">{inner}</binding></visual></toast>")
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn ensure_disk_icon_path() -> Option<PathBuf> {
    let dir = get_registry_dir();
    if fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let icon_path = dir.join("hostmagic-icon.png");
    let needs_write = match fs::metadata(&icon_path) {
        Ok(meta) => meta.len() != LOGO_PNG_BYTES.len() as u64,
        Err(_) => true,
    };
    if needs_write && fs::write(&icon_path, LOGO_PNG_BYTES).is_err() {
        return None;
    }
    Some(icon_path)
}

pub fn init_os_notification_identity() {
    #[cfg(target_os = "windows")]
    {
        platform::init_identity();
    }
}

pub fn send_os_notification(kind: NotificationKind, message: impl Into<String>) {
    let msg = message.into();
    if msg.trim().is_empty() {
        return;
    }

    static NOTIFY_TX: OnceLock<mpsc::Sender<(NotificationKind, String)>> = OnceLock::new();
    let tx = NOTIFY_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(NotificationKind, String)>();
        let _ = std::thread::Builder::new()
            .name("hostmagic-os-notify".to_string())
            .spawn(move || notification_worker(rx));
        tx
    });
    let _ = tx.send((kind, msg));
}

fn notification_worker(rx: mpsc::Receiver<(NotificationKind, String)>) {
    #[cfg(target_os = "windows")]
    platform::worker_init();

    while let Ok((kind, message)) = rx.recv() {
        platform::dispatch(kind, &message);
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{NotificationKind, build_windows_toast_xml, ensure_disk_icon_path};
    use std::path::Path;
    use std::sync::OnceLock;
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::UI::Notifications::{
        NotificationSetting, ToastNotification, ToastNotificationManager,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::core::{HSTRING, PCWSTR};

    const HOSTMAGIC_AUMID: &str = "com.hostmagic.desktop";

    fn encode_wide_nul(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn path_to_file_uri(path: &Path) -> String {
        let normalized = path.to_string_lossy().replace('\\', "/");
        if normalized.starts_with('/') {
            format!("file://{normalized}")
        } else {
            format!("file:///{normalized}")
        }
    }

    fn register_aumid_registry(icon_path: Option<&Path>) {
        let subkey = HSTRING::from(format!(
            r"Software\Classes\AppUserModelId\{HOSTMAGIC_AUMID}"
        ));
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &subkey,
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            tracing::warn!("Failed to register AUMID key: {:?}", status);
            return;
        }

        let display_name = encode_wide_nul("Hostmagic");
        let _ = unsafe {
            RegSetValueExW(
                hkey,
                &HSTRING::from("DisplayName"),
                None,
                REG_SZ,
                Some(&display_name),
            )
        };

        if let Some(p) = icon_path {
            let icon_str = encode_wide_nul(&p.to_string_lossy());
            let _ = unsafe {
                RegSetValueExW(
                    hkey,
                    &HSTRING::from("IconUri"),
                    None,
                    REG_SZ,
                    Some(&icon_str),
                )
            };
        }

        let show_in_settings: [u8; 4] = 1u32.to_le_bytes();
        let _ = unsafe {
            RegSetValueExW(
                hkey,
                &HSTRING::from("ShowInSettings"),
                None,
                REG_DWORD,
                Some(&show_in_settings),
            )
        };

        let _ = unsafe { RegCloseKey(hkey) };
    }

    fn cached_icon_uri() -> Option<&'static str> {
        static ICON_URI: OnceLock<Option<String>> = OnceLock::new();
        ICON_URI
            .get_or_init(|| {
                let p = ensure_disk_icon_path()?;
                register_aumid_registry(Some(&p));
                Some(path_to_file_uri(&p))
            })
            .as_deref()
    }

    pub fn init_identity() {
        static INIT: OnceLock<()> = OnceLock::new();
        INIT.get_or_init(|| {
            let icon = ensure_disk_icon_path();
            register_aumid_registry(icon.as_deref());
            unsafe {
                let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(HOSTMAGIC_AUMID));
            }
        });
    }

    pub fn worker_init() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        init_identity();
    }

    pub fn dispatch(kind: NotificationKind, message: &str) {
        if let Err(err) = dispatch_inner(kind, message) {
            tracing::warn!("OS notification dispatch failed: {err}");
        }
    }

    pub fn dispatch_inner(kind: NotificationKind, message: &str) -> windows::core::Result<()> {
        init_identity();
        let icon_uri = cached_icon_uri();
        let xml = build_windows_toast_xml(kind, message, icon_uri);
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(HOSTMAGIC_AUMID))?;
        if let Ok(setting) = notifier.Setting()
            && setting != NotificationSetting::Enabled
        {
            tracing::debug!("Windows toast notification setting: {:?}", setting);
        }
        notifier.Show(&toast)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{NotificationKind, format_notification_parts};
    use std::process::Command;

    pub fn dispatch(kind: NotificationKind, message: &str) {
        let (heading, body) = format_notification_parts(kind, message);
        let mut cmd = Command::new("osascript");
        cmd.arg("-e").arg("on run argv");
        if let Some(sub) = heading {
            cmd.arg("-e")
                .arg("display notification (item 1 of argv) with title \"Hostmagic\" subtitle (item 2 of argv)")
                .arg("-e")
                .arg("end run")
                .arg("--")
                .arg(&body)
                .arg(sub);
        } else {
            cmd.arg("-e")
                .arg("display notification (item 1 of argv) with title \"Hostmagic\"")
                .arg("-e")
                .arg("end run")
                .arg("--")
                .arg(&body);
        }
        if let Err(err) = cmd.status() {
            tracing::warn!("macOS osascript notification failed: {err}");
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{NotificationKind, ensure_disk_icon_path, format_notification_parts};
    use std::process::Command;

    pub fn dispatch(kind: NotificationKind, message: &str) {
        let (heading, body) = format_notification_parts(kind, message);
        let summary = match heading {
            Some(h) => format!("Hostmagic — {h}"),
            None => "Hostmagic".to_string(),
        };
        let urgency = match kind {
            NotificationKind::Error => "critical",
            NotificationKind::Success | NotificationKind::Info | NotificationKind::Warn => "normal",
        };
        let mut cmd = Command::new("notify-send");
        cmd.arg("--app-name=Hostmagic")
            .arg(format!("--urgency={urgency}"));
        if let Some(icon_path) = ensure_disk_icon_path() {
            cmd.arg(format!("--icon={}", icon_path.display()));
        }
        cmd.arg("--").arg(&summary).arg(&body);
        if let Err(err) = cmd.status() {
            tracing::warn!("Linux notify-send notification failed: {err}");
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod platform {
    use super::NotificationKind;

    pub fn dispatch(_kind: NotificationKind, _message: &str) {}
}
