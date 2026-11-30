# Contributing to Hostmagic

Thank you for your interest in contributing to Hostmagic!

## Development Setup

### Prerequisites
- [Rust toolchain](https://rustup.rs/) (Edition 2024; stable `rustc` with `rustfmt` and `clippy`)
- **Linux only:** system headers required by `eframe`/`egui`, Wayland/X11, and D-Bus tray integration:
  ```bash
  sudo apt-get update && sudo apt-get install -y \
    libgl1-mesa-dev libxkbcommon-dev libdbus-1-dev \
    libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev
  ```

### Workspace Layout
- `crates/hostmagic-core`: Reverse proxy, OAuth 2.0 bridge, detector, port allocator, process manager, `hosts`/DNS sync, autostart, and IDE launchers.
- `crates/hostmagic-app`: Pure-Rust desktop & system tray GUI (`eframe`/`egui`).
- `crates/hostmagic-cli`: `hostmagic` and `hm` CLI binaries.
- `packaging/`: Platform packaging scripts for Windows (Inno Setup), macOS (`.app`/`.dmg`), and Linux (`.deb`/`.tar.gz`).

## Local Checks

Before opening a pull request, please verify:

```bash
# Format check
cargo fmt --all -- --check

# Strict Clippy check
cargo clippy --workspace --all-targets -- -D warnings

# Documentation build check
cargo doc --workspace --no-deps

# Full test suite (unit, integration, and headless UI tests)
cargo test --workspace
```

*(Note on Windows: if `hostmagic-app.exe` is currently running from `target/debug/`, close it before running `cargo test --workspace` so Cargo can relink the binary target.)*

## Guidelines
- Keep OS-specific behavior cleanly isolated behind `#[cfg(target_os = ...)]` or `#[cfg(windows)]` / `#[cfg(unix)]`.
- Preserve `.hostmagic.json` and `~/.hostmagic/projects.json` backwards compatibility.
- Never make destructive modifications to system `hosts` entries outside `# BEGIN hostmagic:<project>` ... `# END hostmagic:<project>` blocks.
- Add tests in `crates/hostmagic-core/tests/`, `crates/hostmagic-cli/tests/`, or `crates/hostmagic-app/tests/` for new functionality or bug fixes.
