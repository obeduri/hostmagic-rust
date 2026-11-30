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
pub mod types;

pub const HOSTMAGIC_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn crate_version() -> &'static str {
    HOSTMAGIC_VERSION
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
