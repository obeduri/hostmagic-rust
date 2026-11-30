//! Native CLI library powering the `hostmagic` and `hm` binaries.

use anyhow::{Context, Result, anyhow};
use clap::{CommandFactory, Parser, Subcommand};
use crossterm::event::{self, Event, KeyCode, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use dialoguer::{Confirm, Input};
use hostmagic_core::autostart::{disable_autostart, enable_autostart, get_autostart_status};
use hostmagic_core::detector::detect_services;
use hostmagic_core::dns::flush_dns_cache;
use hostmagic_core::hosts::{
    clear_hosts_block, ensure_system_hosts_entry, get_hosts_path, is_elevated, open_hosts_file,
    sync_hosts_block,
};
use hostmagic_core::port::allocate_unique_ports;
use hostmagic_core::port_killer::{
    check_and_clean_next_lock, find_process_on_port, free_port_if_occupied, is_process_alive,
};
use hostmagic_core::privileges::disable_macos_pfctl_redirect;
use hostmagic_core::process::{
    ProcessManager, ProcessManagerOptions, build_service_runtime_infos, strip_ansi,
};
use hostmagic_core::proxy::{
    GatewayConfig, GatewayHandle, discover_gateway_port, is_gateway_running,
    publish_gateway_runtime, register_with_gateway, unregister_from_gateway,
};
use hostmagic_core::registry::{
    get_registry_dir, load_app_settings, read_app_lock, read_gateway_runtime,
    register_project_in_dir, remove_gateway_runtime,
};
use hostmagic_core::types::{
    HostmagicConfig, ProjectRegistration, ProxyRoute, ServiceConfig, ServiceType,
};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::{IsTerminal, Write};
use std::net::TcpStream;
use std::path::Path;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Debug, Parser)]
#[command(
    name = "hostmagic",
    version = hostmagic_core::HOSTMAGIC_VERSION,
    about = "Automate local fullstack dev with .test domains, ephemeral ports, and universal OAuth 2.0 across Windows, macOS, and Linux (alias: hm)"
)]
pub struct Cli {
    /// Refresh hostmagic.settings status and routes on the running gateway
    #[arg(long = "rs", alias = "refresh-settings")]
    pub refresh_settings: bool,

    /// Open the system hosts file in your default editor
    #[arg(short = 'H', long = "hostfile", alias = "hostsfile", alias = "hosts")]
    pub hostfile: bool,

    /// Custom editor to open the hosts file with
    #[arg(short = 'e', long = "editor")]
    pub editor: Option<String>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Initialize Hostmagic in the current directory and configure local hosts
    Init {
        #[arg(short = 'y', long = "yes")]
        yes: bool,
        #[arg(short = 'n', long = "name")]
        name: Option<String>,
        #[arg(short = 't', long = "tld")]
        tld: Option<String>,
    },
    /// Start the standalone Hostmagic Gateway & OAuth Bridge
    #[command(visible_aliases = ["server", "gateway"])]
    Start {
        #[arg(short = 'p', long = "port")]
        port: Option<u16>,
        #[arg(long = "oauth-port")]
        oauth_port: Option<u16>,
        #[arg(short = 'o', long = "open")]
        open: bool,
        #[arg(long = "show-project-logs")]
        show_project_logs: bool,
    },
    /// Allocate dynamic ephemeral ports and run all configured services concurrently
    #[command(visible_alias = "dev")]
    Run {
        #[arg(short = 'p', long = "port")]
        port: Option<u16>,
        #[arg(long = "oauth-port")]
        oauth_port: Option<u16>,
    },
    /// Remove Hostmagic domain entries from the system hosts file
    Clean {
        #[arg(short = 'a', long = "all")]
        all: bool,
        #[arg(short = 'y', long = "yes")]
        yes: bool,
    },
    /// Open the system hosts file in your default or specified editor
    #[command(visible_aliases = ["hosts", "hostsfile"])]
    Hostfile {
        #[arg(short = 'e', long = "editor")]
        editor: Option<String>,
    },
    /// Refresh routes and DNS cache on the running gateway
    #[command(name = "refresh-settings", visible_alias = "rs")]
    RefreshSettings {
        #[arg(short = 'p', long = "port")]
        port: Option<u16>,
    },
    /// Configure or inspect OS boot autostart
    #[command(visible_alias = "startup")]
    Autostart {
        #[arg(short = 'e', long = "enable")]
        enable: bool,
        #[arg(short = 'd', long = "disable")]
        disable: bool,
        #[arg(short = 's', long = "status")]
        status: bool,
    },
    /// Launch or focus the Hostmagic native Desktop App
    #[command(visible_alias = "app")]
    Gui,
}

pub fn parse_cli_args<I, T>(itr: I) -> std::result::Result<Cli, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    Cli::try_parse_from(itr)
}

fn visual_width(s: &str) -> usize {
    let clean = strip_ansi(s);
    clean
        .chars()
        .map(|c| {
            let cp = c as u32;
            if matches!(cp, 0x200d | 0xfe00..=0xfe0f) {
                0
            } else if cp >= 0x1f300 || matches!(cp, 0x2600..=0x27bf) {
                2
            } else {
                1
            }
        })
        .sum()
}

pub fn format_concrete_banner(sections: &[Vec<String>]) -> String {
    let max_content = sections
        .iter()
        .flat_map(|s| s.iter())
        .map(|line| visual_width(line))
        .max()
        .unwrap_or(68)
        .max(68);
    let box_width = max_content + 2;
    let rule = "─".repeat(box_width);

    let mut out = String::new();
    out.push_str(&format!("\n┌{rule}┐\n"));
    for (idx, section) in sections.iter().enumerate() {
        if idx > 0 {
            out.push_str(&format!("├{rule}┤\n"));
        }
        for line in section {
            let vw = visual_width(line);
            let pad = " ".repeat(box_width.saturating_sub(vw));
            out.push_str(&format!("│{line}{pad}│\n"));
        }
    }
    out.push_str(&format!("└{rule}┘\n"));
    out
}

pub fn print_concrete_banner(sections: &[Vec<String>]) {
    print!("{}", format_concrete_banner(sections));
}

pub async fn run_cli() -> Result<()> {
    let cli = Cli::parse();

    if cli.refresh_settings {
        return cmd_refresh_settings(None).await;
    }
    if cli.hostfile {
        return cmd_hostfile(cli.editor.as_deref());
    }

    match cli.command {
        Some(Commands::Init { yes, name, tld }) => cmd_init(yes, name, tld).await,
        Some(Commands::Start {
            port,
            oauth_port,
            open,
            show_project_logs,
        }) => cmd_start(port, oauth_port, open, show_project_logs).await,
        Some(Commands::Run { port, oauth_port }) => cmd_run(port, oauth_port).await,
        Some(Commands::Clean { all, yes }) => cmd_clean(all, yes).await,
        Some(Commands::Hostfile { editor }) => cmd_hostfile(editor.as_deref()),
        Some(Commands::RefreshSettings { port }) => cmd_refresh_settings(port).await,
        Some(Commands::Autostart {
            enable,
            disable,
            status: _,
        }) => cmd_autostart(enable, disable),
        Some(Commands::Gui) => cmd_gui(),
        None => {
            Cli::command().print_help()?;
            println!();
            Ok(())
        }
    }
}

fn sanitize_project_name(raw: &str) -> String {
    raw.to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn load_cwd_config(root_dir: &Path) -> Result<HostmagicConfig> {
    let cfg_path = root_dir.join(".hostmagic.json");
    if !cfg_path.exists() {
        return Err(anyhow!(
            ".hostmagic.json not found in current directory. Run `hm init` first."
        ));
    }
    let raw = fs::read_to_string(&cfg_path)
        .with_context(|| format!("Failed reading {}", cfg_path.display()))?;
    let cfg: HostmagicConfig =
        serde_json::from_str(&raw).context("Invalid JSON in .hostmagic.json")?;
    Ok(cfg)
}

async fn cleanup_stale_pfctl_if_needed() {
    if let Some(rt) = read_gateway_runtime()
        && rt.pfctl_active
        && !is_process_alive(rt.pid)
    {
        let _ = disable_macos_pfctl_redirect(false).await;
        let _ = remove_gateway_runtime(rt.pid);
    }
}

async fn wait_for_stop_signal() -> &'static str {
    let notify = Arc::new(Notify::new());
    let signal_reason = Arc::new(std::sync::Mutex::new("SIGINT"));

    let n_ctrlc = notify.clone();
    let r_ctrlc = signal_reason.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            if let Ok(mut g) = r_ctrlc.lock() {
                *g = "SIGINT";
            }
            n_ctrlc.notify_waiters();
        }
    });

    let is_tty = std::io::stdin().is_terminal();
    let raw_guard = if is_tty { enable_raw_mode().ok() } else { None };

    if is_tty && raw_guard.is_some() {
        let n_key = notify.clone();
        let r_key = signal_reason.clone();
        std::thread::spawn(move || {
            loop {
                if event::poll(Duration::from_millis(120)).unwrap_or(false)
                    && let Ok(Event::Key(k)) = event::read()
                {
                    if k.code == KeyCode::Esc {
                        if let Ok(mut g) = r_key.lock() {
                            *g = "ESC";
                        }
                        n_key.notify_waiters();
                        break;
                    }
                    if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
                        if let Ok(mut g) = r_key.lock() {
                            *g = "SIGINT";
                        }
                        n_key.notify_waiters();
                        break;
                    }
                }
            }
        });
    }

    notify.notified().await;
    if raw_guard.is_some() {
        let _ = disable_raw_mode();
    }
    *signal_reason.lock().unwrap_or_else(|e| e.into_inner())
}

fn focus_or_launch_desktop_app() -> Result<()> {
    if let Some(lock) = read_app_lock()
        && is_process_alive(lock.pid)
        && let Ok(mut stream) = TcpStream::connect(("127.0.0.1", lock.control_port))
    {
        let _ = stream.write_all(b"focus\n");
        return Ok(());
    }

    let current_exe = std::env::current_exe().ok();
    let mut candidates = Vec::new();
    if let Some(ref exe) = current_exe
        && let Some(dir) = exe.parent()
    {
        if cfg!(windows) {
            candidates.push(dir.join("hostmagic-app.exe"));
        } else {
            candidates.push(dir.join("hostmagic-app"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(
            "/Applications/Hostmagic.app/Contents/MacOS/hostmagic-app",
        ));
    }
    #[cfg(target_os = "linux")]
    {
        candidates.push(PathBuf::from("/usr/bin/hostmagic-app"));
        candidates.push(PathBuf::from("/usr/local/bin/hostmagic-app"));
    }

    for bin in candidates {
        if bin.exists() {
            Command::new(&bin)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .with_context(|| format!("Failed to launch {}", bin.display()))?;
            return Ok(());
        }
    }

    Err(anyhow!(
        "hostmagic-app binary not found alongside hm or in standard system paths."
    ))
}

async fn cmd_init(yes: bool, name_opt: Option<String>, tld_opt: Option<String>) -> Result<()> {
    let root_dir = std::env::current_dir()?;
    let folder_name = sanitize_project_name(
        root_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("app"),
    );
    let tld = tld_opt.unwrap_or_else(|| "test".to_string());
    let cfg_path = root_dir.join(".hostmagic.json");
    let existing: Option<HostmagicConfig> = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());

    println!("\n[H] Hostmagic Init\n");

    let mut project_name = name_opt
        .or_else(|| existing.as_ref().map(|e| e.name.clone()))
        .unwrap_or(folder_name);

    if !yes {
        project_name = Input::<String>::new()
            .with_prompt(format!("Project name (will be used for .{tld} domains)"))
            .default(project_name)
            .validate_with(|val: &String| -> std::result::Result<(), &str> {
                if val.is_empty()
                    || !val
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
                {
                    Err("Project name must only contain lowercase alphanumeric characters and hyphens.")
                } else {
                    Ok(())
                }
            })
            .interact_text()?;
    }

    println!("Scanning repository for services...");
    let detected = detect_services(&root_dir, &project_name, &tld);
    println!("Found {} service(s).", detected.len());

    if detected.is_empty() {
        println!(
            "Warning: No services or package.json found in current directory or standard subdirectories (frontend/, backend/, apps/)."
        );
    }

    let mut services = Vec::new();
    let mut assigned_ports = HashSet::new();

    for s in detected {
        let svc_dir = if s.relative_path == "." {
            root_dir.clone()
        } else {
            root_dir.join(&s.relative_path)
        };
        let _ = check_and_clean_next_lock(&svc_dir, yes).await;

        let existing_port = existing
            .as_ref()
            .and_then(|e| e.services.iter().find(|item| item.name == s.name))
            .and_then(|item| item.port)
            .filter(|&p| {
                p >= 1024 && !matches!(p, 3000 | 3001 | 5173) && !assigned_ports.contains(&p)
            });

        let assigned_port = if let Some(pref) = existing_port {
            if find_process_on_port(pref).is_some() {
                if free_port_if_occupied(pref, &s.name, yes).await {
                    pref
                } else {
                    let mut p = allocate_unique_ports(1, &[])[0];
                    while assigned_ports.contains(&p) {
                        p = allocate_unique_ports(1, &[])[0];
                    }
                    p
                }
            } else {
                pref
            }
        } else {
            let mut p = allocate_unique_ports(1, &[])[0];
            while assigned_ports.contains(&p) {
                p = allocate_unique_ports(1, &[])[0];
            }
            p
        };
        assigned_ports.insert(assigned_port);

        let tag = match s.service_type {
            ServiceType::Frontend => "[FRONTEND]",
            ServiceType::Backend => "[BACKEND] ",
            ServiceType::Custom => "[CUSTOM]  ",
        };
        println!("  {tag} {}", s.name);
        println!("    Path:    {}", s.relative_path);
        println!("    Command: {}", s.detected_command);
        println!("    Domain:  {}", s.suggested_domain);
        println!("    Port:    {assigned_port}");

        services.push(ServiceConfig {
            name: s.name,
            path: s.relative_path,
            service_type: s.service_type,
            domain: s.suggested_domain,
            command: s.detected_command,
            port_env_var: None,
            port: Some(assigned_port),
            custom_env: None,
        });
    }

    if !yes && !services.is_empty() {
        let confirmed = Confirm::new()
            .with_prompt("Save .hostmagic.json and configure system hosts?")
            .default(true)
            .interact()?;
        if !confirmed {
            println!("Initialization cancelled.");
            return Ok(());
        }
    }

    let config = HostmagicConfig {
        schema: Some(
            "https://raw.githubusercontent.com/obeduri/hostmagic-rust/main/schema.json".into(),
        ),
        name: project_name.clone(),
        tld: Some(tld),
        autostart: existing.as_ref().and_then(|e| e.autostart),
        icon: existing.as_ref().and_then(|e| e.icon.clone()),
        color: existing.as_ref().and_then(|e| e.color.clone()),
        services: services.clone(),
    };

    fs::write(&cfg_path, serde_json::to_string_pretty(&config)?)?;
    println!("Saved configuration to .hostmagic.json");
    let _ = register_project_in_dir(&get_registry_dir(), &config, &root_dir);

    let domains: Vec<String> = services.iter().map(|s| s.domain.clone()).collect();
    if !domains.is_empty() {
        if !is_elevated() && !cfg!(windows) {
            println!("Elevated permissions required for /etc/hosts (sudo prompt may appear)...");
        }
        match sync_hosts_block(&project_name, &domains, false).await {
            Ok(()) => println!(
                "System hosts file updated with {} domain(s).",
                domains.len()
            ),
            Err(e) => {
                eprintln!("Failed to update hosts automatically: {e}");
                println!("Add manually:");
                for d in domains {
                    println!("127.0.0.1  {d}");
                }
            }
        }
    }

    println!("\nHostmagic initialized! Run `hm dev` or open Hostmagic Desktop to start.");
    Ok(())
}

async fn cmd_start(
    port_opt: Option<u16>,
    oauth_port_opt: Option<u16>,
    open_app: bool,
    show_project_logs: bool,
) -> Result<()> {
    cleanup_stale_pfctl_if_needed().await;

    let settings = load_app_settings();
    let port = discover_gateway_port(port_opt).await;
    let oauth_port = oauth_port_opt.unwrap_or(settings.oauth_port);

    let _ = ensure_system_hosts_entry(false).await;
    let _ = flush_dns_cache().await;

    let root_dir = std::env::current_dir()?;
    let cwd_registration = load_cwd_config(&root_dir).ok().and_then(|cfg| {
        let routes: Vec<ProxyRoute> = cfg
            .services
            .iter()
            .filter_map(|s| {
                s.port.map(|p| ProxyRoute {
                    domain: s.domain.clone(),
                    target_port: p,
                    service_name: Some(s.name.clone()),
                    service_type: Some(s.service_type.as_str().to_string()),
                })
            })
            .collect();
        if routes.is_empty() {
            return None;
        }
        let fe_port = cfg
            .services
            .iter()
            .find(|s| s.service_type == ServiceType::Frontend)
            .and_then(|s| s.port);
        let _ = register_project_in_dir(&get_registry_dir(), &cfg, &root_dir);
        Some((
            cfg.name.clone(),
            ProjectRegistration {
                name: cfg.name,
                routes,
                frontend_port: fe_port,
                owner: Some("cli".into()),
                owner_pid: Some(std::process::id()),
                path: Some(root_dir.to_string_lossy().to_string()),
            },
        ))
    });

    if is_gateway_running(port).await {
        println!("\nHostmagic Gateway is already active on port {port}.");
        if let Some((pname, reg)) = &cwd_registration {
            let _ = register_with_gateway(port, reg).await;
            let domains: Vec<String> = reg.routes.iter().map(|r| r.domain.clone()).collect();
            let _ = sync_hosts_block(pname, &domains, false).await;
            println!("  Synchronized active routes for [{pname}].");
        }

        // Trigger autostart on stopped projects marked autostart
        if let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_millis(2000))
            .build()
            && let Ok(resp) = client
                .get(format!("http://127.0.0.1:{port}/__hostmagic/api/projects"))
                .send()
                .await
            && let Ok(json) = resp.json::<Value>().await
            && let Some(arr) = json.get("projects").and_then(|v| v.as_array())
        {
            for p in arr {
                if p.get("autostart").and_then(|b| b.as_bool()) == Some(true)
                    && p.get("status").and_then(|s| s.as_str()) != Some("running")
                {
                    let _ = client
                        .post(format!(
                            "http://127.0.0.1:{port}/__hostmagic/api/projects/start"
                        ))
                        .json(&serde_json::json!({
                            "name": p.get("name"),
                            "path": p.get("path")
                        }))
                        .send()
                        .await;
                }
            }
        }

        if open_app {
            let _ = focus_or_launch_desktop_app();
        }
        return Ok(());
    }

    if !free_port_if_occupied(port, "Hostmagic Gateway", true).await {
        return Err(anyhow!("Port {port} is occupied and could not be freed."));
    }
    if oauth_port != 0 && oauth_port != port {
        let _ = free_port_if_occupied(oauth_port, "OAuth Callback Bridge", true).await;
    }

    let initial_proj = cwd_registration.map(|(_, reg)| reg);
    let gw = GatewayHandle::start(
        GatewayConfig {
            port,
            oauth_port,
            registry_dir: get_registry_dir(),
            sync_hosts_on_route_change: true,
            show_project_logs,
            focus_app_port: None,
        },
        initial_proj.clone(),
        None,
    )
    .await?;

    publish_gateway_runtime(&get_registry_dir(), port, oauth_port, "cli", false);
    let auto_started = gw.auto_start_projects().await;

    let mut sections = vec![
        vec!["  [H] Hostmagic Gateway & OAuth Bridge".to_string()],
        vec![
            "  ▪ [STATUS]  http://hostmagic.settings (Desktop Status)".to_string(),
            format!("  ▪ [OAUTH]   http://localhost:{oauth_port} (OAuth 2.0 Bridge)"),
            format!("  ▪ [GATEWAY] http://localhost:{port} (Reverse Proxy)"),
        ],
    ];
    if let Some(ref p) = initial_proj {
        let mut proj_sec = vec![format!("  ▪ Preloaded Project: {}", p.name)];
        for r in &p.routes {
            let url = if port == 80 {
                format!("http://{}", r.domain)
            } else {
                format!("http://{}:{port}", r.domain)
            };
            proj_sec.push(format!(
                "    -> {}: {url}",
                r.service_name.as_deref().unwrap_or(&r.domain)
            ));
        }
        sections.push(proj_sec);
    }
    if !auto_started.is_empty() {
        sections.push(vec![format!(
            "  ▪ Auto-started Projects: {}",
            auto_started.join(", ")
        )]);
    }
    sections.push(vec![
        "  Central Gateway active (listening for multi-project traffic).".into(),
        "  Press ESC or Ctrl+C at any time to gracefully stop.".into(),
    ]);
    print_concrete_banner(&sections);

    if open_app {
        let _ = focus_or_launch_desktop_app();
    }

    let sig = wait_for_stop_signal().await;
    println!("\nReceived {sig}, stopping Hostmagic Gateway...");
    gw.stop().await;
    println!("Hostmagic Gateway stopped gracefully.");
    Ok(())
}

async fn cmd_run(port_opt: Option<u16>, oauth_port_opt: Option<u16>) -> Result<()> {
    cleanup_stale_pfctl_if_needed().await;

    let root_dir = std::env::current_dir()?;
    let mut config = load_cwd_config(&root_dir)?;
    if config.services.is_empty() {
        return Err(anyhow!("No services configured in .hostmagic.json."));
    }

    let settings = load_app_settings();
    let gw_port = discover_gateway_port(port_opt).await;
    let oauth_port = oauth_port_opt.unwrap_or(settings.oauth_port);

    let _ = register_project_in_dir(&get_registry_dir(), &config, &root_dir);
    let _ = ensure_system_hosts_entry(false).await;

    // Migrate missing or standard ports
    let mut existing_ports: HashSet<u16> = config
        .services
        .iter()
        .filter_map(|s| s.port)
        .filter(|&p| p >= 1024 && !matches!(p, 3000 | 3001 | 5173))
        .collect();
    let mut needs_save = false;
    for s in &mut config.services {
        let valid = s
            .port
            .is_some_and(|p| p >= 1024 && !matches!(p, 3000 | 3001 | 5173));
        if !valid {
            let mut allocated = allocate_unique_ports(1, &[])[0];
            while existing_ports.contains(&allocated) {
                allocated = allocate_unique_ports(1, &[])[0];
            }
            s.port = Some(allocated);
            existing_ports.insert(allocated);
            needs_save = true;
        }
    }
    if needs_save {
        fs::write(
            root_dir.join(".hostmagic.json"),
            serde_json::to_string_pretty(&config)?,
        )?;
        println!("Migrated services to dedicated random ports in .hostmagic.json.");
    }

    for s in &config.services {
        let svc_dir = if s.path == "." || s.path.is_empty() {
            root_dir.clone()
        } else {
            root_dir.join(&s.path)
        };
        let _ = check_and_clean_next_lock(&svc_dir, true).await;
        if let Some(p) = s.port {
            let _ = free_port_if_occupied(p, &s.name, true).await;
        }
    }

    let runtimes = build_service_runtime_infos(&config, oauth_port);
    let proxy_routes: Vec<ProxyRoute> = runtimes
        .iter()
        .map(|r| ProxyRoute {
            domain: r.service.domain.clone(),
            target_port: r.port,
            service_name: Some(r.service.name.clone()),
            service_type: Some(r.service.service_type.as_str().to_string()),
        })
        .collect();
    let fe_port = runtimes
        .iter()
        .find(|r| r.service.service_type == ServiceType::Frontend)
        .or_else(|| (runtimes.len() == 1).then(|| &runtimes[0]))
        .map(|r| r.port);

    let registration = ProjectRegistration {
        name: config.name.clone(),
        routes: proxy_routes,
        frontend_port: fe_port,
        owner: Some("cli".into()),
        owner_pid: Some(std::process::id()),
        path: Some(root_dir.to_string_lossy().to_string()),
    };

    let gateway_was_active = is_gateway_running(gw_port).await;
    let in_proc_gw: Option<Arc<GatewayHandle>> = if gateway_was_active {
        println!("Connected to active Hostmagic Gateway on port {gw_port}.");
        let _ = register_with_gateway(gw_port, &registration).await;
        None
    } else {
        if !free_port_if_occupied(gw_port, "Hostmagic Reverse Proxy", true).await {
            return Err(anyhow!(
                "Port {gw_port} is required for Hostmagic Reverse Proxy."
            ));
        }
        if oauth_port != 0 && oauth_port != gw_port {
            let _ = free_port_if_occupied(oauth_port, "OAuth Callback Bridge", true).await;
        }
        let gw = GatewayHandle::start(
            GatewayConfig {
                port: gw_port,
                oauth_port,
                registry_dir: get_registry_dir(),
                sync_hosts_on_route_change: true,
                show_project_logs: false,
                focus_app_port: None,
            },
            Some(registration.clone()),
            None,
        )
        .await?;
        publish_gateway_runtime(&get_registry_dir(), gw_port, oauth_port, "cli", false);
        Some(gw)
    };

    let mut svc_lines = Vec::new();
    for info in &runtimes {
        let role = match info.service.service_type {
            ServiceType::Frontend => "[FRONTEND]",
            ServiceType::Backend => "[BACKEND] ",
            ServiceType::Custom => "[CUSTOM]  ",
        };
        let url_display = if gw_port == 80 {
            info.url.clone()
        } else {
            format!("{}:{gw_port}", info.url)
        };
        svc_lines.push(format!("  ▪ {role} {}: {url_display}", info.service.name));
    }
    if config
        .services
        .iter()
        .any(|s| s.service_type == ServiceType::Frontend)
    {
        svc_lines.push(format!(
            "  ▪ [OAUTH]    localhost:{oauth_port}: http://localhost:{oauth_port} (OAuth Bridge)"
        ));
    }
    let gw_msg = if gateway_was_active {
        format!("Joined shared Port {gw_port} Gateway (multi-project concurrent mode)")
    } else {
        format!("Port {gw_port} Gateway active (multi-project concurrent reverse proxy)")
    };
    print_concrete_banner(&[
        vec![format!("  [H] Hostmagic [{}]", config.name)],
        svc_lines,
        vec![
            format!("  {gw_msg}"),
            "  Press ESC or Ctrl+C at any time to gracefully stop all services.".into(),
        ],
    ]);

    let pm = ProcessManager::new(ProcessManagerOptions {
        quiet: false,
        gateway_port: if gateway_was_active {
            Some(gw_port)
        } else {
            None
        },
        log_store: in_proc_gw.as_ref().map(|g| g.log_store()),
    });

    for info in &runtimes {
        pm.start_service(&root_dir, info, Some(&config.name))
            .await?;
    }

    tokio::select! {
        sig = wait_for_stop_signal() => {
            println!("\nReceived {sig}, stopping all services cleanly...");
        }
        Some((svc, code)) = pm.wait_for_any_exit() => {
            println!("\nService [{svc}] exited (code {:?}); stopping remaining services...", code);
        }
    }

    pm.stop_all().await;
    if let Some(gw) = in_proc_gw {
        gw.stop().await;
    } else {
        let _ = unregister_from_gateway(gw_port, &config.name).await;
    }
    println!("All services stopped cleanly.");
    Ok(())
}

async fn cmd_clean(all: bool, yes: bool) -> Result<()> {
    let root_dir = std::env::current_dir()?;
    let project_name: Option<String> = if all {
        Some("*".into())
    } else {
        load_cwd_config(&root_dir).ok().map(|c| c.name)
    };

    if all && !yes {
        let confirmed = Confirm::new()
            .with_prompt("Remove ALL Hostmagic entries across ALL projects from your hosts file?")
            .default(false)
            .interact()?;
        if !confirmed {
            println!("Clean cancelled.");
            return Ok(());
        }
    }

    if !is_elevated() && !cfg!(windows) {
        println!("Elevated permissions required for /etc/hosts (sudo prompt may appear)...");
    }

    clear_hosts_block(project_name.as_deref(), false).await?;
    println!("Hosts file cleaned and DNS cache flushed.");
    Ok(())
}

fn cmd_hostfile(editor: Option<&str>) -> Result<()> {
    let hosts_path = get_hosts_path();
    println!("Hosts file location: {}", hosts_path.display());
    let (_, used) = open_hosts_file(editor, None)?;
    println!("Opened hosts file using {used}.");
    Ok(())
}

async fn cmd_refresh_settings(port_opt: Option<u16>) -> Result<()> {
    println!("\nRefreshing Hostmagic settings & routes...");
    if let Err(e) = ensure_system_hosts_entry(false).await {
        println!("  Warning (hosts sync): {e}");
    } else {
        let _ = flush_dns_cache().await;
        println!("  System hosts file & DNS cache refreshed.");
    }

    let gw_port = discover_gateway_port(port_opt).await;
    let active = is_gateway_running(gw_port).await;
    let root_dir = std::env::current_dir()?;
    if let Ok(cfg) = load_cwd_config(&root_dir)
        && !cfg.services.is_empty()
    {
        let routes: Vec<ProxyRoute> = cfg
            .services
            .iter()
            .filter_map(|s| {
                s.port.map(|p| ProxyRoute {
                    domain: s.domain.clone(),
                    target_port: p,
                    service_name: Some(s.name.clone()),
                    service_type: Some(s.service_type.as_str().to_string()),
                })
            })
            .collect();
        let fe_port = cfg
            .services
            .iter()
            .find(|s| s.service_type == ServiceType::Frontend)
            .and_then(|s| s.port);

        if active {
            let reg = ProjectRegistration {
                name: cfg.name.clone(),
                routes: routes.clone(),
                frontend_port: fe_port,
                owner: Some("cli".into()),
                owner_pid: Some(std::process::id()),
                path: Some(root_dir.to_string_lossy().to_string()),
            };
            let _ = register_with_gateway(gw_port, &reg).await;
            println!(
                "  Synchronized active routes for [{}] on port {gw_port}.",
                cfg.name
            );
        }

        let domains: Vec<String> = routes.into_iter().map(|r| r.domain).collect();
        let _ = sync_hosts_block(&cfg.name, &domains, false).await;
    }

    if !active {
        println!(
            "\nHostmagic gateway is not currently running. Run `hm dev` or open Hostmagic Desktop."
        );
    }
    Ok(())
}

fn cmd_autostart(enable: bool, disable: bool) -> Result<()> {
    if enable {
        enable_autostart().map_err(|e| anyhow!(e))?;
        println!("Hostmagic configured to start automatically on OS boot.");
        return Ok(());
    }
    if disable {
        disable_autostart().map_err(|e| anyhow!(e))?;
        println!("Hostmagic OS boot startup disabled.");
        return Ok(());
    }
    let st = get_autostart_status();
    println!("\nHostmagic OS Startup Status:");
    println!("  Platform: {}", st.platform);
    println!(
        "  Status:   {}",
        if st.enabled {
            "ENABLED (Starts on Boot)"
        } else {
            "DISABLED"
        }
    );
    if let Some(cmd) = st.command {
        println!("  Command:  {cmd}");
    }
    println!();
    Ok(())
}

fn cmd_gui() -> Result<()> {
    focus_or_launch_desktop_app()?;
    println!("Hostmagic Desktop App launched/focused.");
    Ok(())
}
