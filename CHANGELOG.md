# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.4.1] - 2026-12-08

### Fixed
- **CI Release Build:** Resolved Clippy lints (`StartTunnelRequest` struct & redundant closure removal) so cross-platform release artifacts build and publish cleanly.

## [1.4.0] - 2026-12-08

### Added
- **1-Click Public Tunneling (`https://hostmagic.app/t/<slug>/`):** Expose any running project directly from the project row with a single click, backed by automatic `cloudflared` binary bootstrapping (`~/.hostmagic/bin/`) and persistent slugs.
- **Google Account Sign-In Handoff:** Seamless browser Google OAuth flow returning a desktop session token to Hostmagic Desktop via local loopback (`hostmagic://auth` fallback).
- **Zero-Config OAuth 2.0 Injection:** Automatically injects `AUTH_TRUST_HOST`, `NEXTAUTH_URL`, and `AUTH_URL` in memory when a tunnel is active without touching `.env` files on disk.

## [1.3.2] - 2026-11-30

### Changed
- **Dependency Updates:** Upgraded `dirs` to `7.0`, `rand` to `0.10` (migrating `port.rs` to `rand::RngExt`), `sha2` to `0.11`, and refreshed transitive dependencies (`sysinfo`, `webbrowser`, `zune-core`).

### Fixed
- **Formatting & Windows Path Handling:** Applied `cargo fmt` across workspace files updated for Windows `canonicalize_clean` verbatim `\\?\` path stripping so all cross-platform CI checks pass cleanly.

## [1.3.1] - 2026-11-30

### Changed
- **Windows PowerShell & Windows Terminal Execution:** Replaced `cmd.exe /C` service execution with PowerShell 7 (`pwsh.exe` preferred, falling back to `powershell.exe`) configured with UTF-8 console output, quoted executable call prefixing (`&`), `$PROFILE` preservation, and PowerShell 5.1 `&&` chain compatibility.
- **Interactive Terminal Launcher:** Updated Windows terminal launching to prefer `wt.exe` (Windows Terminal) with resolved `pwsh.exe` / `powershell.exe` for CLI sessions, and direct `CREATE_NEW_CONSOLE` PowerShell spawning when Windows Terminal is absent.
- **First Published Release with v1.3.0 Improvements:** Includes the built-in GitHub Releases auto-updater (`SHA256SUMS.txt` verified) and Windows Registry / package-manager `PATH` hydration introduced in `1.3.0`.

## [1.3.0] - 2026-11-30

### Added
- **Built-In Release Checker & Auto-Updater:** Automatically checks GitHub Releases (`obeduri/hostmagic-rust`) on startup (configurable in Preferences) and via **Help → Check for Updates...** or **About Hostmagic**, verifies installers against `SHA256SUMS.txt` using SHA-256, and runs silent platform updates (Windows Inno Setup `/SILENT`, macOS `.dmg` replacement, Linux `.deb`).
- **Software Update UI & Masthead Alert:** Added a live **Software Update** modal with release notes, download progress bar, checksum notice, and a clickable masthead `UPDATE` pill when a newer release is detected.

### Fixed
- **Service & IDE Package-Manager `PATH` Resolution:** Fixed case-sensitive `"PATH"` lookup wiping Windows `"Path"` entries (such as `bun`, `npm`, `pnpm`, `nodejs`, and System32) when launching services, added in-process Windows `HKCU`/`HKLM` Registry `Path` and toolchain variable hydration, Unix login-shell `$PATH` loading, and standard package-manager bin discovery across Windows, macOS, and Linux.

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
