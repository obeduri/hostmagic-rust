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
