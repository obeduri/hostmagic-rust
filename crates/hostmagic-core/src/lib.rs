//! Core engine for Hostmagic: local `.test` domain reverse proxying, WebSocket
//! upgrades, Universal OAuth 2.0 `localhost` bridging, process lifecycle
//! management, service/monorepo detection, and cross-OS `hosts` synchronization.

pub mod autostart;
pub mod detector;
pub mod dns;
pub mod hosts;
pub mod ide;
pub mod port;
pub mod port_killer;
pub mod privileges;
pub mod process;
pub mod proxy;
pub mod registry;
pub mod tunnel;
pub mod types;
pub mod updater;

pub const HOSTMAGIC_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn crate_version() -> &'static str {
    HOSTMAGIC_VERSION
}

/// Like `std::fs::canonicalize`, but on Windows strips the verbatim `\\?\`
/// (and `\\?\UNC\`) prefix so paths stay usable by Node/Next.js and other tools.
pub fn canonicalize_clean<P: AsRef<std::path::Path>>(p: P) -> std::io::Result<std::path::PathBuf> {
    let resolved = std::fs::canonicalize(p)?;
    Ok(strip_verbatim_prefix(&resolved))
}

/// Removes a Windows verbatim `\\?\` prefix from a path, if present.
pub fn strip_verbatim_prefix(p: &std::path::Path) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return std::path::PathBuf::from(rest);
    }
    p.to_path_buf()
}

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Suppresses transient console windows when spawning background CLI tools
/// from a Windows GUI subsystem process (`windows_subsystem = "windows"`).
pub fn hide_command_window(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Async equivalent of [`hide_command_window`] for `tokio::process::Command`.
pub fn hide_tokio_command_window(
    cmd: &mut tokio::process::Command,
) -> &mut tokio::process::Command {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(target_os = "windows")]
fn encode_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Windows registry hive selector for in-process registry helpers.
#[cfg(target_os = "windows")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinRegRoot {
    CurrentUser,
    LocalMachine,
}

#[cfg(target_os = "windows")]
fn win_reg_hkey(root: WinRegRoot) -> windows_sys::Win32::System::Registry::HKEY {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    match root {
        WinRegRoot::CurrentUser => HKEY_CURRENT_USER,
        WinRegRoot::LocalMachine => HKEY_LOCAL_MACHINE,
    }
}

/// Checks whether a value exists under `<root>\<subkey>\<value_name>` in-process
/// via the Win32 Registry API without spawning `reg.exe`.
#[cfg(target_os = "windows")]
pub fn win_reg_value_exists(root: WinRegRoot, subkey: &str, value_name: &str) -> bool {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };

    let root_hkey = win_reg_hkey(root);
    let subkey_w = encode_wide_nul(subkey);
    let value_w = encode_wide_nul(value_name);
    let mut hkey: HKEY = std::ptr::null_mut();
    let open_status =
        unsafe { RegOpenKeyExW(root_hkey, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) };
    if open_status != ERROR_SUCCESS {
        return false;
    }

    let query_status = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    query_status == ERROR_SUCCESS
}

#[cfg(target_os = "windows")]
fn win_reg_read_raw(
    root: WinRegRoot,
    subkey: &str,
    value_name: &str,
) -> Option<(
    windows_sys::Win32::System::Registry::REG_VALUE_TYPE,
    Vec<u8>,
)> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, KEY_READ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };

    let root_hkey = win_reg_hkey(root);
    let subkey_w = encode_wide_nul(subkey);
    let value_w = encode_wide_nul(value_name);
    let mut hkey: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(root_hkey, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return None;
    }

    let mut val_type: REG_VALUE_TYPE = 0;
    let mut byte_len: u32 = 0;
    let size_status = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null(),
            &mut val_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if size_status != ERROR_SUCCESS || byte_len == 0 {
        unsafe {
            RegCloseKey(hkey);
        }
        return None;
    }

    let mut buf = vec![0u8; byte_len as usize];
    let mut actual_bytes = byte_len;
    let read_status = unsafe {
        RegQueryValueExW(
            hkey,
            value_w.as_ptr(),
            std::ptr::null(),
            &mut val_type,
            buf.as_mut_ptr(),
            &mut actual_bytes,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    if read_status != ERROR_SUCCESS {
        return None;
    }
    buf.truncate(actual_bytes as usize);
    Some((val_type, buf))
}

/// Reads a `REG_SZ` or `REG_EXPAND_SZ` string value from `<root>\<subkey>\<value_name>`
/// using the Win32 Registry API.
#[cfg(target_os = "windows")]
pub fn win_reg_read_string(root: WinRegRoot, subkey: &str, value_name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{REG_EXPAND_SZ, REG_SZ};

    let (val_type, buf) = win_reg_read_raw(root, subkey, value_name)?;
    if val_type != REG_SZ && val_type != REG_EXPAND_SZ {
        return None;
    }

    let wide: Vec<u16> = buf
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    Some(
        String::from_utf16_lossy(&wide)
            .trim_end_matches('\0')
            .to_string(),
    )
}

/// Reads a `REG_BINARY` value from `<root>\<subkey>\<value_name>` using the Win32 Registry API.
#[cfg(target_os = "windows")]
pub fn win_reg_read_binary(root: WinRegRoot, subkey: &str, value_name: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Registry::REG_BINARY;

    let (val_type, buf) = win_reg_read_raw(root, subkey, value_name)?;
    (val_type == REG_BINARY).then_some(buf)
}
