# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.2.1] - 2026-11-30

### Fixed
- **Windows Console Flash Suppression:** Added shared `hide_command_window` and `hide_tokio_command_window` (`CREATE_NO_WINDOW`) helpers across `hosts`, `dns`, `autostart`, `ide`, `port_killer`, `process`, and desktop startup URL-scheme registration, plus `-WindowStyle Hidden` for elevated UAC PowerShell hosts updates.
- **In-Process Windows Autostart Check:** Replaced periodic `reg.exe query` subprocess polling with a direct Win32 Registry API check (`windows_hkcu_value_exists`) so background status refreshes never spawn console processes.

## [1.2.0] - 2026-11-29

### Added
- **Pure-Rust 3-Crate Workspace:** `hostmagic-core`, `hostmagic-app` (desktop & system tray GUI), and `hostmagic-cli` (`hostmagic` and `hm` binaries) with zero Node.js runtime or WebView dependencies.
- **Reverse Proxy & WebSocket Tunneling:** `tokio` + `hyper` HTTP/1.1 gateway routing `.test` domains, `localhost` fallback resolution, HMR/SSE unbuffered headers, and bidirectional WebSocket upgrades.
- **Universal OAuth 2.0 Bridge:** Dedicated `localhost:3000` callback listener with `redirect_uri` rewriting, `state` + `Set-Cookie` correlation, `__Secure-`/`__Host-` sanitization, and hash-preserving redirect HTML.
- **Native Desktop & Tray App:** Built with `eframe`/`egui`, `tray-icon`, native menu bar, OS toast notifications, Light/Dark themes, 24 vector project icons, 12 color swatches, live ANSI log viewer, standalone custom route manager, preferences modal with live port rebinding, and `hostmagic://open` deep linking.
- **Service & Process Management:** Monorepo/framework detector (`bun`, `pnpm`, `yarn`, `npm`), ephemeral port allocator (`40000–65535`), in-memory environment injection, `.next/dev/lock` cleanup, Win32 Job Objects / Unix process-group tree termination, and 29+ IDE/terminal launchers.
- **Cross-OS Packaging & CI:** Windows Inno Setup installer, macOS `.app`/`.dmg` packager (with transient `pfctl` port-80 forwarding), Linux `.deb` packager (with `setcap` in `postinst`), and GitHub Actions CI & tag release workflow.
