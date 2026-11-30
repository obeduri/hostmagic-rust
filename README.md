<div align="center">
  <img src="assets/icons/hostmagic.png" alt="Hostmagic Logo" width="84" height="84" />
  <h1>Hostmagic</h1>
  <p><strong>Local <code>.test</code> domains, zero-conflict ephemeral ports, HTTP/WebSocket reverse proxying, and Universal OAuth 2.0 bridging — 100% pure Rust.</strong></p>
  <p>
    <a href="https://github.com/obeduri/hostmagic-rust/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/obeduri/hostmagic-rust/release.yml?branch=main&style=flat-square&label=CI" alt="CI Status" /></a>
    <a href="https://github.com/obeduri/hostmagic-rust/releases"><img src="https://img.shields.io/github/v/release/obeduri/hostmagic-rust?style=flat-square&color=d93200&label=release" alt="Latest Release" /></a>
    <img src="https://img.shields.io/badge/rust-2024%20edition-0a0a0a?style=flat-square&logo=rust" alt="Rust Edition 2024" />
    <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-4a4a45?style=flat-square" alt="Platforms" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0e6b3a?style=flat-square" alt="MIT License" /></a>
  </p>
</div>

---

Stop juggling `localhost:3000`, `localhost:5173`, `EADDRINUSE` collisions, and broken third-party OAuth redirects across multiple full-stack repos.

**Hostmagic** gives every local project clean domains like `http://myapp.test` and `http://backend.myapp.test`, assigns collision-free ephemeral internal ports (`40000–65535`), tunnels HTTP & WebSocket HMR traffic through a single native Rust gateway, and bridges strict OAuth 2.0 providers through `http://localhost:3000` — with **no Node.js runtime requirement and no browser/WebView UI**.

---

## Why Hostmagic?

- **Pure-Rust Native Desktop, Tray & CLI:** Built with `eframe`/`egui` (`glow`), `tray-icon`, `tokio`, and `hyper`. Zero Electron, zero WebView2/WebKitGTK, and zero JS runtime dependency.
- **Zero Port Conflicts:** Automatically allocates unused high ports (`40000–65535`) for every service and injects `PORT` (plus optional `portEnvVar`), `APP_URL`, `CORS_ORIGIN`, `NEXT_PUBLIC_API_URL`, `VITE_API_URL`, and `NEXTAUTH_URL` in memory — without touching your `.env` files.
- **Universal OAuth 2.0 Bridge (`:3000`):** Rewrites `.test` OAuth `redirect_uri` parameters to `http://localhost:3000`, correlates `state` + `Set-Cookie`, strips `__Secure-`/`__Host-` prefixes and `Secure` flags for local HTTP, and bounces callbacks (including `#hash` fragments) cleanly back to `http://<project>.test`.
- **WebSocket & HMR Ready:** Bidirectional `Upgrade: websocket` tunneling plus `Cache-Control: no-store` and `X-Accel-Buffering: no` for Next.js, Vite, Astro, and SSE streams.
- **Smart Service & Monorepo Detection:** Auto-discovers root apps, `frontend/`+`backend/`, `apps/*`, `packages/*`, and `services/*` directories across `bun`, `pnpm`, `yarn`, and `npm`.
- **Non-Destructive `hosts` Sync & DNS Flush:** Isolates all entries inside `# BEGIN hostmagic:<project>` ... `# END hostmagic:<project>` blocks with automatic backup and OS DNS cache flushing.
- **Desktop + CLI Coexistence:** `hostmagic-app` and `hm`/`hostmagic` share one registry and runtime discovery (`~/.hostmagic/gateway.json`). Run `hm dev` in a terminal while inspecting live ANSI logs in the Desktop app — or start/stop everything from the GUI and system tray.

---

## Architecture

```mermaid
flowchart LR
    B["Browser / App<br/>http://myapp.test"] --> GW["Hostmagic Gateway (:80)<br/>hyper HTTP/1.1 + WS"]
    OAuth["OAuth Provider Callback<br/>http://localhost:3000"] --> Bridge["OAuth 2.0 Bridge (:3000)<br/>state + cookie relay"]
    Bridge -->|"302 / hash bounce"| B
    GW -->|"myapp.test"| FE["Frontend Service<br/>127.0.0.1:41201"]
    GW -->|"backend.myapp.test"| BE["Backend API<br/>127.0.0.1:41202"]
    GW -.->|"OAuth rewrite + cookie mirror"| Bridge
    App["hostmagic-app (GUI & Tray)"] <-->|"In-process or IPC"| GW
    CLI["hm / hostmagic CLI"] <-->|"register / logs / status"| GW
```

---

## Features at a Glance

### Desktop & System Tray (`hostmagic-app`)
- **Collapsible Project Accordions:** Grouped per-project status (`RUNNING`, `STOPPED`, `CLI`), service roles, clickable `http://<domain>` links, and live assigned ports.
- **Customization:** 24 built-in vector project icons, 12 architectural color swatches + custom hex picker, and per-project autostart toggles.
- **Live ANSI Logs Modal:** Real-time streamed logs over broadcast/SSE with SGR color rendering, auto-scroll, clear, and clipboard copy.
- **Custom Routes & External Hosts:** Persist standalone custom routes (`~/.hostmagic/custom-routes.json`) for any local port and inspect non-Hostmagic entries in your system `hosts` file.
- **29+ IDE & Terminal Launchers:** One-click open in Antigravity, VS Code, Cursor, Windsurf, Claude Code, Codex, Zed, Sublime Text, JetBrains IDEs, native terminals, and file managers.
- **Preferences & Single-Instance Deep Linking:** Light/Dark themes, live-rebinding gateway & OAuth ports, close-to-tray, start minimized (`--minimized`), and `hostmagic://open?domain=...` URI handling.

### Native CLI (`hostmagic` & `hm`)
Both `hostmagic` and the short `hm` binary are included:

| Command | Aliases | Description |
| --- | --- | --- |
| `hm init` | — | Scan repo, detect services, write `.hostmagic.json`, and sync `hosts` (`-y`, `-n`, `-t`) |
| `hm dev` | `hm run` | Allocate ports, clean stale `.next/dev/lock`, start services, and join/host the gateway |
| `hm start` | `server`, `gateway` | Run standalone gateway + OAuth bridge (`-p`, `--oauth-port`, `-o`, `--show-project-logs`) |
| `hm clean` | — | Remove Hostmagic `hosts` entries for the current project (or `--all` projects) |
| `hm hostfile` | `hosts`, `hostsfile` | Open the system `hosts` file (`-e <editor>` or `-H`) |
| `hm refresh-settings` | `hm rs`, `hm --rs` | Refresh `hosts`, flush DNS cache, and sync routes with the active gateway |
| `hm autostart` | `startup` | Enable, disable, or inspect OS boot startup (`--enable`, `--disable`, `--status`) |
| `hm gui` | `app` | Launch or focus the native Hostmagic Desktop App |

---

## Installation

### Prebuilt Binaries
Download the installer or archive for your platform from the [GitHub Releases](https://github.com/obeduri/hostmagic-rust/releases) page:

- **Windows (`x86_64`):** `Hostmagic-<version>-windows-x64-setup.exe` (Inno Setup installer registering `hostmagic-app`, `hostmagic`, `hm`, `PATH`, and `hostmagic://`) or portable `.zip`.
- **macOS (Apple Silicon & Intel):** `Hostmagic-<version>-macos-universal.dmg` containing `Hostmagic.app` (plus universal CLI archive `.tar.gz`).
- **Linux (`x86_64`):** `hostmagic_<version>_amd64.deb` (grants `cap_net_bind_service=+ep` on install so `:80` works without root) or portable `.tar.gz`.

### Building from Source

Prerequisites: [Rust toolchain](https://rustup.rs/) (Edition 2024).

On **Linux**, install the desktop windowing and tray system headers first:
```bash
sudo apt-get update && sudo apt-get install -y \
  libgl1-mesa-dev libxkbcommon-dev libdbus-1-dev \
  libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev
```

Then build, test, and run:
```bash
# Run all unit, integration, and headless UI tests
cargo test --workspace

# Build optimized release binaries (target/release/hostmagic-app, hostmagic, hm)
cargo build --release --workspace

# Launch the native desktop & tray app
cargo run -p hostmagic-app

# Run the CLI
cargo run -p hostmagic-cli --bin hm -- --help
```

---

## Quick Start

1. **Initialize a project** (from your project root, or add it directly in `hostmagic-app`):
   ```bash
   hm init
   ```
   This detects your services and writes `.hostmagic.json`.

2. **Start developing:**
   ```bash
   hm dev
   ```
   Open `http://<your-project>.test` in your browser. Press `ESC` or `Ctrl+C` to stop cleanly.

3. **Example `.hostmagic.json`:**
   ```json
   {
     "$schema": "https://raw.githubusercontent.com/obeduri/hostmagic-rust/main/schema.json",
     "name": "acme",
     "tld": "test",
     "autostart": false,
     "services": [
       {
         "name": "web",
         "path": "frontend",
         "type": "frontend",
         "domain": "acme.test",
         "command": "pnpm dev",
         "port": 44100
       },
       {
         "name": "api",
         "path": "backend",
         "type": "backend",
         "domain": "backend.acme.test",
         "command": "pnpm dev",
         "portEnvVar": "API_PORT",
         "port": 44101
       }
     ]
   }
   ```

---

## Configuration & Data Compatibility

Hostmagic maintains full schema parity with `.hostmagic.json` and `~/.hostmagic/projects.json` (v1.2.0):

| File | Purpose |
| --- | --- |
| `<project>/.hostmagic.json` | Project services, domains, commands, and optional appearance settings |
| `~/.hostmagic/projects.json` | Global known project registry |
| `~/.hostmagic/custom-routes.json` | Standalone persisted custom routes |
| `~/.hostmagic/app-settings.json` | Theme, gateway/OAuth ports, close-to-tray, start minimized |
| `~/.hostmagic/gateway.json` | Live gateway port/PID runtime discovery |
| `~/.hostmagic/app.lock` | Desktop app single-instance IPC port & PID |

---

## OS Privileges & Packaging

- **Windows:** Non-admin processes can usually bind port `80` directly (unless IIS / `HTTP.sys` claims it). Editing `C:\Windows\System32\drivers\etc\hosts` triggers a UAC prompt automatically when elevation is required. Build installer with `packaging/windows/hostmagic.iss`.
- **macOS:** Binding port `80` in `hostmagic-app` supports a one-click transient `pfctl` loopback forwarding anchor (`com.hostmagic`) cleaned up automatically on quit. Package `.app` & `.dmg` with `bash packaging/macos/build_dmg.sh`.
- **Linux:** Package `.deb` & `.tar.gz` with `bash packaging/linux/build_packages.sh`. The `.deb` `postinst` runs `setcap 'cap_net_bind_service=+ep'` so port `80` binds without running the GUI as root, and `hostmagic-app` also supports one-click `pkexec setcap` from the UI.

---

## Workspace Crates

- [`crates/hostmagic-core`](crates/hostmagic-core) — Pure-Rust reverse proxy, WebSocket tunnel, OAuth 2.0 bridge, process manager, service/monorepo detector, port allocator, `hosts` & DNS sync, autostart, and 29+ IDE launchers.
- [`crates/hostmagic-app`](crates/hostmagic-app) — Native `eframe`/`egui` desktop UI, vector icons, ANSI log viewer, system tray, native menu bar, and OS notifications.
- [`crates/hostmagic-cli`](crates/hostmagic-cli) — Native `hostmagic` and `hm` CLI binaries.

---

## Contributing & Security

- Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) to get started.
- To report a security issue, please review [SECURITY.md](SECURITY.md).
- Release history is tracked in [CHANGELOG.md](CHANGELOG.md).

## License

MIT License — see [LICENSE](LICENSE). Bundled fonts (`Inter` and `Jersey 10` under `assets/fonts/`) are licensed under the SIL Open Font License 1.1.
