use crate::notifications::{NotificationKind, send_os_notification};
use hostmagic_core::autostart::{disable_autostart, enable_autostart, is_autostart_enabled};
use hostmagic_core::detector::detect_services;
use hostmagic_core::dns::flush_dns_cache;
use hostmagic_core::hosts::{
    ExternalHostEntry, clear_hosts_block, ensure_system_hosts_entry, open_hosts_file,
    read_external_hosts_entries, sync_hosts_block,
};
use hostmagic_core::ide::launch_ide;
use hostmagic_core::port::allocate_unique_ports;
use hostmagic_core::port_killer::{check_and_clean_next_lock, is_process_alive};
#[cfg(target_os = "macos")]
use hostmagic_core::privileges::enable_macos_pfctl_redirect;
#[cfg(target_os = "linux")]
use hostmagic_core::privileges::setup_linux_setcap;
use hostmagic_core::privileges::{
    Port80Capability, disable_macos_pfctl_redirect, inspect_port80_capability,
};
use hostmagic_core::process::{LogEvent, LogStore};
use hostmagic_core::proxy::{
    GatewayConfig, GatewayHandle, is_gateway_running, publish_gateway_runtime,
};
use hostmagic_core::registry::{
    get_known_projects, get_registry_dir, load_app_settings, load_custom_routes, now_millis,
    read_gateway_runtime, register_project, remove_app_lock, remove_gateway_runtime,
    save_app_settings, unregister_project, update_project_appearance, write_app_lock,
};
use hostmagic_core::tunnel::api_client::TunnelApiClient;
use hostmagic_core::tunnel::auth::{
    clear_auth_session, generate_login_state, load_auth_session, save_auth_session,
    start_loopback_auth_listener,
};
use hostmagic_core::tunnel::env::tunnel_oauth_env_vars;
use hostmagic_core::tunnel::manager::{StartTunnelRequest, TunnelManager};
use hostmagic_core::tunnel::{CloudEndpoints, DesktopAuthSession, TunnelState};
use hostmagic_core::types::{
    AppLockInfo, AppSettings, CustomRouteEntry, DashboardProjectInfo, HostmagicConfig,
    ServiceConfig, ServiceType,
};
use hostmagic_core::updater::{
    AvailableUpdate, UpdateCheckOutcome, UpdateInstallKind, check_for_updates,
    download_and_verify_update, launch_verified_installer,
};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayMode {
    Starting,
    Primary {
        port: u16,
        oauth_port: u16,
        pfctl_active: bool,
    },
    AttachedCli {
        port: u16,
        oauth_port: u16,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        current_version: String,
    },
    Available(AvailableUpdate),
    Downloading {
        version: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Installing {
        version: String,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub struct AppSnapshot {
    pub mode: GatewayMode,
    pub projects: Vec<DashboardProjectInfo>,
    pub custom_routes: Vec<CustomRouteEntry>,
    pub external_hosts: Vec<ExternalHostEntry>,
    pub settings: AppSettings,
    pub autostart_enabled: bool,
    pub port80_cap: Port80Capability,
    pub active_log_target: Option<String>,
    pub active_logs: Vec<String>,
    pub show_window_requested: bool,
    pub open_preferences_requested: bool,
    pub highlighted_domain: Option<String>,
    pub update_state: UpdateState,
    pub cloud_auth: Option<DesktopAuthSession>,
    pub cloud_login_in_progress: bool,
    pub tunnels: HashMap<String, TunnelState>,
    pub quit_ready: bool,
}

impl Default for AppSnapshot {
    fn default() -> Self {
        let settings = load_app_settings();
        let port80_cap = inspect_port80_capability(settings.gateway_port);
        Self {
            mode: GatewayMode::Starting,
            projects: load_offline_projects(),
            custom_routes: load_custom_routes(),
            external_hosts: read_external_hosts_entries(),
            settings,
            autostart_enabled: is_autostart_enabled(),
            port80_cap,
            active_log_target: None,
            active_logs: Vec::new(),
            show_window_requested: false,
            open_preferences_requested: false,
            highlighted_domain: None,
            update_state: UpdateState::Idle,
            cloud_auth: load_auth_session(),
            cloud_login_in_progress: false,
            tunnels: HashMap::new(),
            quit_ready: false,
        }
    }
}

#[derive(Debug)]
pub enum AppCommand {
    Refresh,
    StartProject {
        name_or_path: String,
    },
    StopProject {
        name: String,
    },
    RestartProject {
        name: String,
    },
    RestartAll,
    StopAll,
    AddOrInitProject {
        path: PathBuf,
        start_now: bool,
    },
    ForgetProject {
        name: String,
    },
    SaveProjectCustomize {
        name: String,
        icon: Option<String>,
        color: Option<String>,
        autostart: bool,
    },
    AddCustomRoute(CustomRouteEntry),
    DeleteCustomRoute {
        domain: String,
        project_name: String,
    },
    OpenIde {
        ide_id: String,
        project_name: String,
        path: String,
    },
    ToggleAutostart(bool),
    SaveAppSettings(AppSettings),
    OpenHostsFile,
    FlushDnsAndSync,
    SetupPort80Privilege,
    SelectLogTarget(Option<String>),
    ClearLogs(String),
    CheckForUpdates {
        manual: bool,
    },
    DownloadAndInstallUpdate(AvailableUpdate),
    ApplyDownloadedUpdate {
        path: PathBuf,
        update: AvailableUpdate,
    },
    StartCloudLogin,
    SignOutCloud,
    CompleteCloudLoginCode {
        code: String,
        state: String,
    },
    StartTunnel {
        project_name: String,
        desired_slug: Option<String>,
    },
    StopTunnel {
        project_name: String,
    },
    Shutdown,
}

pub struct BackendHandle {
    pub snapshot: Arc<RwLock<AppSnapshot>>,
    pub tx: mpsc::UnboundedSender<AppCommand>,
    os_notifications_enabled: bool,
    recorded_notifications: Arc<RwLock<Vec<(NotificationKind, String)>>>,
}

impl BackendHandle {
    pub fn for_test(snapshot: AppSnapshot, tx: mpsc::UnboundedSender<AppCommand>) -> Self {
        Self {
            snapshot: Arc::new(RwLock::new(snapshot)),
            tx,
            os_notifications_enabled: false,
            recorded_notifications: Arc::new(RwLock::new(Vec::new())),
        }
    }

    pub fn send(&self, cmd: AppCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn set_theme_immediate(&self, theme: hostmagic_core::types::AppTheme, persist: bool) {
        if let Ok(mut g) = self.snapshot.write() {
            g.settings.theme = theme;
        }
        if persist {
            let mut disk = load_app_settings();
            disk.theme = theme;
            let _ = save_app_settings(&disk);
        }
    }

    pub fn notify(&self, kind: NotificationKind, msg: impl Into<String>) {
        let message = msg.into();
        if self.os_notifications_enabled {
            send_os_notification(kind, message);
        } else if let Ok(mut rec) = self.recorded_notifications.write() {
            rec.push((kind, message));
        }
    }

    pub fn recorded_notifications(&self) -> Vec<(NotificationKind, String)> {
        self.recorded_notifications
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

fn push_toast_shared(
    _snapshot: &Arc<RwLock<AppSnapshot>>,
    kind: NotificationKind,
    msg: impl Into<String>,
) {
    send_os_notification(kind, msg);
}

pub fn start_backend(
    runtime: &tokio::runtime::Handle,
    ctx: egui::Context,
    initial_domain: Option<String>,
) -> Arc<BackendHandle> {
    let snapshot = Arc::new(RwLock::new(AppSnapshot {
        highlighted_domain: initial_domain,
        ..AppSnapshot::default()
    }));
    let (tx, rx) = mpsc::unbounded_channel();
    let tx_actor = tx.clone();
    let handle = Arc::new(BackendHandle {
        snapshot: snapshot.clone(),
        tx,
        os_notifications_enabled: true,
        recorded_notifications: Arc::new(RwLock::new(Vec::new())),
    });

    runtime.spawn(backend_actor(snapshot, rx, tx_actor, ctx));
    handle
}

async fn start_control_ipc_listener(
    snapshot: Arc<RwLock<AppSnapshot>>,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    ctx: egui::Context,
) -> Option<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.ok()?;
    let port = listener.local_addr().ok()?.port();
    let _ = write_app_lock(&AppLockInfo {
        pid: std::process::id(),
        control_port: port,
    });

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let snap = snapshot.clone();
            let tx = cmd_tx.clone();
            let c = ctx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stream).lines();
                if let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if let Ok(mut g) = snap.write() {
                        g.show_window_requested = true;
                        if let Some(dom) = trimmed.strip_prefix("open-domain:") {
                            let d = dom.trim();
                            if !d.is_empty() {
                                g.highlighted_domain = Some(d.to_string());
                            }
                        }
                    }
                    if let Some(rest) = trimmed.strip_prefix("auth-code:")
                        && let Some((code, state)) = rest.split_once('|')
                    {
                        let _ = tx.send(AppCommand::CompleteCloudLoginCode {
                            code: code.trim().to_string(),
                            state: state.trim().to_string(),
                        });
                    }
                    c.request_repaint();
                }
            });
        }
    });

    Some(port)
}

async fn start_primary_gateway(
    port: u16,
    oauth_port: u16,
    ctrl_port: Option<u16>,
    log_store: LogStore,
) -> anyhow::Result<(Arc<GatewayHandle>, u16, bool)> {
    let cap = inspect_port80_capability(port);
    match GatewayHandle::start(
        GatewayConfig {
            port,
            oauth_port,
            registry_dir: get_registry_dir(),
            sync_hosts_on_route_change: true,
            show_project_logs: false,
            focus_app_port: ctrl_port,
        },
        None,
        Some(log_store.clone()),
    )
    .await
    {
        Ok(gw) => {
            publish_gateway_runtime(&get_registry_dir(), port, oauth_port, "app", false);
            Ok((gw, port, false))
        }
        Err(err) => {
            if matches!(cap, Port80Capability::NeedsSetup { .. }) && port < 1024 {
                let fallback_port = if cfg!(target_os = "macos") {
                    18080
                } else {
                    8080
                };
                let gw = GatewayHandle::start(
                    GatewayConfig {
                        port: fallback_port,
                        oauth_port,
                        registry_dir: get_registry_dir(),
                        sync_hosts_on_route_change: true,
                        show_project_logs: false,
                        focus_app_port: ctrl_port,
                    },
                    None,
                    Some(log_store),
                )
                .await?;
                publish_gateway_runtime(
                    &get_registry_dir(),
                    fallback_port,
                    oauth_port,
                    "app",
                    false,
                );
                Ok((gw, fallback_port, false))
            } else {
                Err(err)
            }
        }
    }
}

async fn fetch_attached_projects(port: u16) -> Option<Vec<DashboardProjectInfo>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(1200))
        .build()
        .ok()?;
    let resp = client
        .get(format!("http://127.0.0.1:{port}/__hostmagic/api/projects"))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    serde_json::from_value(val.get("projects")?.clone()).ok()
}

async fn fetch_attached_logs(port: u16, target: &str) -> Option<Vec<String>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(1200))
        .build()
        .ok()?;
    let encoded: String = url::form_urlencoded::byte_serialize(target.as_bytes()).collect();
    let resp = client
        .get(format!(
            "http://127.0.0.1:{port}/__hostmagic/api/logs?target={encoded}"
        ))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: serde_json::Value = resp.json().await.ok()?;
    serde_json::from_value(val.get("logs")?.clone()).ok()
}

fn load_offline_projects() -> Vec<DashboardProjectInfo> {
    get_known_projects()
        .into_iter()
        .map(|p| {
            let services = p
                .services
                .iter()
                .map(|s| hostmagic_core::types::DashboardServiceInfo {
                    name: s.name.clone(),
                    path: s.path.clone(),
                    service_type: s.service_type,
                    domain: s.domain.clone(),
                    command: s.command.clone(),
                    port_env_var: s.port_env_var.clone(),
                    port: s.port,
                    custom_env: s.custom_env.clone(),
                    url: format!("http://{}", s.domain),
                    live_port: s.port,
                })
                .collect();
            let routes = p
                .services
                .iter()
                .map(|s| hostmagic_core::types::ProxyRoute {
                    domain: s.domain.clone(),
                    target_port: s.port.unwrap_or(0),
                    service_name: Some(s.name.clone()),
                    service_type: Some(s.service_type.as_str().to_string()),
                })
                .collect();
            DashboardProjectInfo {
                name: p.name,
                path: p.path,
                tld: p.tld,
                icon: p.icon,
                color: p.color,
                autostart: p.autostart.unwrap_or(false),
                status: "stopped".into(),
                services,
                routes,
                started_by_gateway: false,
                owner: None,
                owner_pid: None,
            }
        })
        .collect()
}

async fn refresh_snapshot_state(
    snapshot: &Arc<RwLock<AppSnapshot>>,
    primary_gw: &Option<Arc<GatewayHandle>>,
) {
    let settings = load_app_settings();
    let autostart_enabled = is_autostart_enabled();
    let custom_routes = load_custom_routes();
    let external_hosts = read_external_hosts_entries();
    let port80_cap = inspect_port80_capability(settings.gateway_port);

    let mode = snapshot
        .read()
        .map(|g| g.mode.clone())
        .unwrap_or(GatewayMode::Starting);

    let projects = match (&mode, primary_gw) {
        (_, Some(gw)) => gw.get_dashboard_projects().await,
        (GatewayMode::AttachedCli { port, .. }, None) => {
            let mut offline = load_offline_projects();
            if let Some(mut remote) = fetch_attached_projects(*port).await {
                for off in offline.drain(..) {
                    if !remote
                        .iter()
                        .any(|r| r.name.eq_ignore_ascii_case(&off.name))
                    {
                        remote.push(off);
                    }
                }
                remote
            } else {
                offline
            }
        }
        _ => load_offline_projects(),
    };

    let log_target = snapshot
        .read()
        .ok()
        .and_then(|g| g.active_log_target.clone());
    let logs = if let Some(ref target) = log_target {
        match (&mode, primary_gw) {
            (_, Some(gw)) => Some(resolve_logs_for_target(&gw.log_store(), target, &projects)),
            (GatewayMode::AttachedCli { port, .. }, None) => {
                fetch_attached_logs(*port, target).await
            }
            _ => None,
        }
    } else {
        None
    };

    if let Ok(mut g) = snapshot.write() {
        g.settings = settings;
        g.autostart_enabled = autostart_enabled;
        g.custom_routes = custom_routes;
        g.external_hosts = external_hosts;
        g.port80_cap = port80_cap;
        g.projects = projects;
        if let Some(l) = logs {
            g.active_logs = l;
        }
    }
}

fn resolve_logs_for_target(
    store: &LogStore,
    target: &str,
    projects: &[DashboardProjectInfo],
) -> Vec<String> {
    let direct = store.get(target);
    if !direct.is_empty() {
        return direct;
    }
    let lower = target.trim().to_ascii_lowercase();
    let mut aggregated = Vec::new();
    if let Some(proj) = projects
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(&lower))
    {
        for s in &proj.services {
            aggregated.extend(store.get(&s.domain));
        }
    }
    aggregated
}

fn init_or_add_project_local(folder: &Path) -> anyhow::Result<HostmagicConfig> {
    let resolved =
        hostmagic_core::canonicalize_clean(folder).unwrap_or_else(|_| folder.to_path_buf());
    if !resolved.exists() {
        return Err(anyhow::anyhow!(
            "Directory not found: {}",
            resolved.display()
        ));
    }
    let cfg_path = resolved.join(".hostmagic.json");
    if cfg_path.exists() {
        let raw = fs::read_to_string(&cfg_path)?;
        let config: HostmagicConfig = serde_json::from_str(&raw)?;
        let _ = register_project(&config, &resolved)?;
        return Ok(config);
    }

    let proj_name: String = resolved
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("app")
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let tld = "test".to_string();
    let detected = detect_services(&resolved, &proj_name, &tld);
    let mut services = Vec::new();
    if detected.is_empty() {
        let p = allocate_unique_ports(1, &[])[0];
        services.push(ServiceConfig {
            name: "web".into(),
            path: ".".into(),
            service_type: ServiceType::Frontend,
            domain: format!("{proj_name}.{tld}"),
            command: "npm run dev".into(),
            port_env_var: None,
            port: Some(p),
            custom_env: None,
        });
    } else {
        let ports = allocate_unique_ports(detected.len(), &[]);
        for (i, d) in detected.into_iter().enumerate() {
            services.push(ServiceConfig {
                name: d.name,
                path: d.relative_path,
                service_type: d.service_type,
                domain: d.suggested_domain,
                command: d.detected_command,
                port_env_var: None,
                port: Some(ports[i]),
                custom_env: None,
            });
        }
    }

    let config = HostmagicConfig {
        schema: Some(
            "https://raw.githubusercontent.com/obeduri/hostmagic-rust/main/schema.json".into(),
        ),
        name: proj_name,
        tld: Some(tld),
        autostart: None,
        icon: None,
        color: None,
        services,
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&config)?)?;
    let _ = register_project(&config, &resolved)?;
    Ok(config)
}

fn attached_port(snapshot: &RwLock<AppSnapshot>) -> Option<u16> {
    if let Ok(g) = snapshot.read()
        && let GatewayMode::AttachedCli { port, .. } = g.mode
    {
        Some(port)
    } else {
        None
    }
}

async fn shutdown_gateway_for_exit(
    primary_gw: &mut Option<Arc<GatewayHandle>>,
    pfctl_active: bool,
) {
    if let Some(gw) = primary_gw.take() {
        gw.stop().await;
    }
    if pfctl_active {
        let _ = disable_macos_pfctl_redirect(true).await;
    }
    let _ = remove_app_lock(std::process::id());
}

fn spawn_update_check(snapshot: Arc<RwLock<AppSnapshot>>, ctx: egui::Context, manual: bool) {
    {
        let Ok(mut g) = snapshot.write() else {
            return;
        };
        if matches!(
            g.update_state,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::Installing { .. }
        ) {
            return;
        }
        g.update_state = UpdateState::Checking;
    }
    ctx.request_repaint();

    tokio::spawn(async move {
        let current = hostmagic_core::HOSTMAGIC_VERSION.to_string();
        match check_for_updates(&current).await {
            Ok(UpdateCheckOutcome::UpdateAvailable(u)) => {
                let ver = u.version.clone();
                if let Ok(mut g) = snapshot.write() {
                    g.update_state = UpdateState::Available(u);
                }
                if !manual {
                    push_toast_shared(
                        &snapshot,
                        NotificationKind::Info,
                        format!("Hostmagic v{ver} is available (Help → Check for Updates)."),
                    );
                }
            }
            Ok(UpdateCheckOutcome::UpToDate) => {
                if let Ok(mut g) = snapshot.write() {
                    g.update_state = if manual {
                        UpdateState::UpToDate {
                            current_version: current,
                        }
                    } else {
                        UpdateState::Idle
                    };
                }
            }
            Err(e) => {
                tracing::warn!("Update check failed: {e:#}");
                if let Ok(mut g) = snapshot.write() {
                    g.update_state = if manual {
                        UpdateState::Error(format!("{e:#}"))
                    } else {
                        UpdateState::Idle
                    };
                }
            }
        }
        ctx.request_repaint();
    });
}

fn spawn_update_download(
    snapshot: Arc<RwLock<AppSnapshot>>,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    ctx: egui::Context,
    update: hostmagic_core::updater::AvailableUpdate,
) {
    {
        let Ok(mut g) = snapshot.write() else {
            return;
        };
        if matches!(
            g.update_state,
            UpdateState::Downloading { .. } | UpdateState::Installing { .. }
        ) {
            return;
        }
        g.update_state = UpdateState::Downloading {
            version: update.version.clone(),
            downloaded_bytes: 0,
            total_bytes: (update.asset.size > 0).then_some(update.asset.size),
        };
    }
    ctx.request_repaint();

    tokio::spawn(async move {
        let updates_dir = get_registry_dir().join("updates");
        let ver = update.version.clone();
        let mut last_ui_tick = std::time::Instant::now() - Duration::from_secs(1);

        let res = download_and_verify_update(&update, &updates_dir, false, |done, total| {
            let is_complete = total.is_some_and(|t| done >= t);
            if done == 0 || is_complete || last_ui_tick.elapsed() >= Duration::from_millis(120) {
                last_ui_tick = std::time::Instant::now();
                if let Ok(mut g) = snapshot.write() {
                    g.update_state = UpdateState::Downloading {
                        version: ver.clone(),
                        downloaded_bytes: done,
                        total_bytes: total,
                    };
                }
                ctx.request_repaint();
            }
        })
        .await;

        match res {
            Ok(path) => {
                let _ = cmd_tx.send(AppCommand::ApplyDownloadedUpdate { path, update });
            }
            Err(e) => {
                let msg = format!("{e:#}");
                tracing::warn!("Update download/verify failed: {msg}");
                if let Ok(mut g) = snapshot.write() {
                    g.update_state = UpdateState::Error(msg.clone());
                }
                push_toast_shared(
                    &snapshot,
                    NotificationKind::Error,
                    format!("Update failed: {msg}"),
                );
                ctx.request_repaint();
            }
        }
    });
}

async fn backend_actor(
    snapshot: Arc<RwLock<AppSnapshot>>,
    mut rx: mpsc::UnboundedReceiver<AppCommand>,
    cmd_tx: mpsc::UnboundedSender<AppCommand>,
    ctx: egui::Context,
) {
    tracing::info!("backend_actor: start");
    let ctrl_port = start_control_ipc_listener(snapshot.clone(), cmd_tx.clone(), ctx.clone()).await;
    tracing::info!("backend_actor: control ipc port={ctrl_port:?}");

    let tunnel_manager = TunnelManager::new();
    let pending_login_state: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));

    // Publish offline registry + hosts projects immediately so the first frame is never empty
    refresh_snapshot_state(&snapshot, &None).await;
    ctx.request_repaint();
    tracing::info!("backend_actor: initial offline snapshot refreshed");

    // Cleanup orphaned macOS pfctl anchor from prior crash if needed
    if let Some(rt) = read_gateway_runtime()
        && rt.pfctl_active
        && !is_process_alive(rt.pid)
    {
        let _ = disable_macos_pfctl_redirect(false).await;
        let _ = remove_gateway_runtime(rt.pid);
    }

    let settings = load_app_settings();
    let log_store = LogStore::new();
    let mut log_rx = log_store.subscribe();

    let mut primary_gw: Option<Arc<GatewayHandle>> = None;
    let mut pfctl_active = false;

    tracing::info!(
        "backend_actor: probing gateway on :{}",
        settings.gateway_port
    );
    if is_gateway_running(settings.gateway_port).await {
        tracing::info!(
            "backend_actor: detected active CLI gateway on :{}",
            settings.gateway_port
        );
        if let Ok(mut g) = snapshot.write() {
            g.mode = GatewayMode::AttachedCli {
                port: settings.gateway_port,
                oauth_port: settings.oauth_port,
            };
        }
        ctx.request_repaint();
        push_toast_shared(
            &snapshot,
            NotificationKind::Info,
            format!(
                "Attached to active CLI Gateway on :{}",
                settings.gateway_port
            ),
        );
    } else {
        tracing::info!("backend_actor: starting primary gateway");
        match start_primary_gateway(
            settings.gateway_port,
            settings.oauth_port,
            ctrl_port,
            log_store.clone(),
        )
        .await
        {
            Ok((gw, bound_port, pf)) => {
                tracing::info!("backend_actor: primary gateway active on :{bound_port}");
                pfctl_active = pf;
                primary_gw = Some(gw.clone());
                if let Ok(mut g) = snapshot.write() {
                    g.mode = GatewayMode::Primary {
                        port: bound_port,
                        oauth_port: settings.oauth_port,
                        pfctl_active: pf,
                    };
                }
                ctx.request_repaint();
                if bound_port != settings.gateway_port {
                    push_toast_shared(
                        &snapshot,
                        NotificationKind::Warn,
                        format!(
                            "Port {} needs privileges; Gateway active on :{bound_port}",
                            settings.gateway_port
                        ),
                    );
                }

                // Launch autostart projects asynchronously so initial UI never stalls
                let gw_auto = gw;
                let snap_auto = snapshot.clone();
                let ctx_auto = ctx.clone();
                tokio::spawn(async move {
                    let started = gw_auto.auto_start_projects().await;
                    if !started.is_empty() {
                        push_toast_shared(
                            &snap_auto,
                            NotificationKind::Success,
                            format!("Auto-started: {}", started.join(", ")),
                        );
                    }
                    refresh_snapshot_state(&snap_auto, &Some(gw_auto)).await;
                    ctx_auto.request_repaint();
                });
            }
            Err(e) => {
                tracing::error!("backend_actor: gateway failed: {e}");
                if let Ok(mut g) = snapshot.write() {
                    g.mode = GatewayMode::Error(e.to_string());
                }
                ctx.request_repaint();
                push_toast_shared(
                    &snapshot,
                    NotificationKind::Error,
                    format!("Gateway failed: {e}"),
                );
            }
        }
    }

    tracing::info!("backend_actor: ensuring hosts & flushing dns");
    let _ = ensure_system_hosts_entry(true).await;
    let _ = flush_dns_cache().await;

    tracing::info!("backend_actor: full snapshot refresh");
    refresh_snapshot_state(&snapshot, &primary_gw).await;
    ctx.request_repaint();

    if settings.auto_check_updates {
        let tx_upd = cmd_tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let _ = tx_upd.send(AppCommand::CheckForUpdates { manual: false });
        });
    }

    tracing::info!("backend_actor: entering event loop");

    let mut poll_interval = tokio::time::interval(Duration::from_millis(900));
    loop {
        tokio::select! {
            _ = poll_interval.tick() => {
                let current_mode = snapshot.read().map(|g| g.mode.clone()).unwrap_or(GatewayMode::Starting);
                if let GatewayMode::AttachedCli { port, oauth_port } = current_mode
                    && !is_gateway_running(port).await
                {
                    // External CLI exited; transition into Primary Mode!
                    if let Ok((gw, bound_port, pf)) = start_primary_gateway(port, oauth_port, ctrl_port, log_store.clone()).await {
                        pfctl_active = pf;
                        primary_gw = Some(gw);
                        if let Ok(mut g) = snapshot.write() {
                            g.mode = GatewayMode::Primary { port: bound_port, oauth_port, pfctl_active: pf };
                        }
                        push_toast_shared(&snapshot, NotificationKind::Info, format!("CLI gateway exited; Hostmagic App claimed :{bound_port}."));
                    }
                }
                refresh_snapshot_state(&snapshot, &primary_gw).await;
                ctx.request_repaint();
            }
            Ok(LogEvent { target, line }) = log_rx.recv() => {
                let active_target = snapshot.read().ok().and_then(|g| g.active_log_target.clone());
                if let Some(ref active_t) = active_target {
                    let active_l = active_t.to_ascii_lowercase();
                    if target == active_l {
                        if let Ok(mut g) = snapshot.write() {
                            g.active_logs.push(line);
                            if g.active_logs.len() > 1000 {
                                g.active_logs.remove(0);
                            }
                        }
                        ctx.request_repaint();
                    }
                }
            }
            Some(cmd) = rx.recv() => {
                match cmd {
                    AppCommand::Refresh => {
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::StartProject { name_or_path } => {
                        if let Some(ref gw) = primary_gw {
                            match gw.start_project_by_name_or_path(&name_or_path).await {
                                Ok(name) => push_toast_shared(&snapshot, NotificationKind::Success, format!("Started {name}.")),
                                Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                            }
                        } else if let Some(port) = attached_port(&snapshot) {
                            let client = reqwest::Client::new();
                            match client.post(format!("http://127.0.0.1:{port}/__hostmagic/api/projects/start")).json(&json!({"name": name_or_path})).send().await {
                                Ok(r) if r.status().is_success() => push_toast_shared(&snapshot, NotificationKind::Success, format!("Started {name_or_path}.")),
                                Ok(r) => {
                                    let txt = r.text().await.unwrap_or_default();
                                    push_toast_shared(&snapshot, NotificationKind::Error, format!("Start failed: {txt}"));
                                }
                                Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                            }
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::StopProject { name } => {
                        let key = name.trim().to_ascii_lowercase();
                        let _ = tunnel_manager.stop_tunnel(&key).await;
                        if let Some(ref gw) = primary_gw {
                            gw.set_project_tunnel_env(&name, None);
                        }
                        if let Ok(mut g) = snapshot.write() {
                            g.tunnels.remove(&key);
                        }
                        if let Some(ref gw) = primary_gw {
                            let _ = gw.stop_project_by_name(&name).await;
                            push_toast_shared(&snapshot, NotificationKind::Info, format!("Stopped {name}."));
                        } else if let Some(port) = attached_port(&snapshot) {
                            let _ = reqwest::Client::new()
                                .post(format!("http://127.0.0.1:{port}/__hostmagic/api/projects/stop"))
                                .json(&json!({"name": name}))
                                .send()
                                .await;
                            push_toast_shared(&snapshot, NotificationKind::Info, format!("Stopped {name}."));
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::RestartProject { name } => {
                        if let Some(ref gw) = primary_gw {
                            match gw.start_project_by_name_or_path(&name).await {
                                Ok(_) => push_toast_shared(&snapshot, NotificationKind::Success, format!("Restarted {name}.")),
                                Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                            }
                        } else if let Some(port) = attached_port(&snapshot) {
                            let _ = reqwest::Client::new()
                                .post(format!("http://127.0.0.1:{port}/__hostmagic/api/projects/restart"))
                                .json(&json!({"name": name}))
                                .send()
                                .await;
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::RestartAll => {
                        let running: Vec<String> = snapshot
                            .read()
                            .map(|g| g.projects.iter().filter(|p| p.status == "running").map(|p| p.name.clone()).collect())
                            .unwrap_or_default();
                        let att = attached_port(&snapshot);
                        for name in running {
                            if let Some(ref gw) = primary_gw {
                                let _ = gw.start_project_by_name_or_path(&name).await;
                            } else if let Some(port) = att {
                                let _ = reqwest::Client::new()
                                    .post(format!("http://127.0.0.1:{port}/__hostmagic/api/projects/restart"))
                                    .json(&json!({"name": name}))
                                    .send()
                                    .await;
                            }
                        }
                        push_toast_shared(&snapshot, NotificationKind::Success, "Restarted running projects.");
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::StopAll => {
                        tunnel_manager.stop_all().await;
                        if let Ok(mut g) = snapshot.write() {
                            g.tunnels.clear();
                        }
                        let running: Vec<String> = snapshot
                            .read()
                            .map(|g| g.projects.iter().filter(|p| p.status == "running").map(|p| p.name.clone()).collect())
                            .unwrap_or_default();
                        let att = attached_port(&snapshot);
                        for name in running {
                            if let Some(ref gw) = primary_gw {
                                gw.set_project_tunnel_env(&name, None);
                                let _ = gw.stop_project_by_name(&name).await;
                            } else if let Some(port) = att {
                                let _ = reqwest::Client::new()
                                    .post(format!("http://127.0.0.1:{port}/__hostmagic/api/projects/stop"))
                                    .json(&json!({"name": name}))
                                    .send()
                                    .await;
                            }
                        }
                        push_toast_shared(&snapshot, NotificationKind::Info, "Stopped running projects.");
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::AddOrInitProject { path, start_now } => {
                        for s in ["frontend", "backend", "."] {
                            let _ = check_and_clean_next_lock(&path.join(s), true).await;
                        }
                        match init_or_add_project_local(&path) {
                            Ok(cfg) => {
                                let domains: Vec<String> = cfg.services.iter().map(|s| s.domain.clone()).collect();
                                if !domains.is_empty() {
                                    let _ = sync_hosts_block(&cfg.name, &domains, true).await;
                                }
                                if start_now {
                                    if let Some(ref gw) = primary_gw {
                                        let _ = gw.start_project_by_name_or_path(&cfg.name).await;
                                    } else if let Some(port) = attached_port(&snapshot) {
                                        let _ = reqwest::Client::new()
                                            .post(format!("http://127.0.0.1:{port}/__hostmagic/api/projects/start"))
                                            .json(&json!({"name": cfg.name}))
                                            .send()
                                            .await;
                                    }
                                }
                                push_toast_shared(&snapshot, NotificationKind::Success, format!("Added project {}.", cfg.name));
                            }
                            Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::ForgetProject { name } => {
                        if let Some(ref gw) = primary_gw {
                            let _ = gw.stop_project_by_name(&name).await;
                            gw.unregister_project(&name).await;
                        }
                        let _ = unregister_project(&name);
                        let _ = clear_hosts_block(Some(&name), true).await;
                        push_toast_shared(&snapshot, NotificationKind::Info, format!("Deleted {name} from Hostmagic."));
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::SaveProjectCustomize { name, icon, color, autostart } => {
                        match update_project_appearance(&name, icon, color, Some(autostart)) {
                            Ok(true) => push_toast_shared(&snapshot, NotificationKind::Success, format!("Saved settings for {name}.")),
                            Ok(false) => push_toast_shared(&snapshot, NotificationKind::Warn, format!("Project {name} not in registry yet.")),
                            Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::AddCustomRoute(entry) => {
                        if let Some(ref gw) = primary_gw {
                            match gw.add_custom_route(entry.clone()).await {
                                Ok(()) => push_toast_shared(&snapshot, NotificationKind::Success, format!("Added route {}", entry.domain)),
                                Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                            }
                        } else if let Some(port) = attached_port(&snapshot) {
                            let _ = reqwest::Client::new()
                                .post(format!("http://127.0.0.1:{port}/__hostmagic/api/routes"))
                                .json(&json!({
                                    "projectName": entry.project_name,
                                    "serviceName": entry.service_name,
                                    "domain": entry.domain,
                                    "targetPort": entry.target_port,
                                    "type": entry.service_type
                                }))
                                .send()
                                .await;
                            push_toast_shared(&snapshot, NotificationKind::Success, format!("Added route {}", entry.domain));
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::DeleteCustomRoute { domain, project_name } => {
                        if let Some(ref gw) = primary_gw {
                            match gw.delete_custom_route(&domain, &project_name).await {
                                Ok(()) => push_toast_shared(&snapshot, NotificationKind::Info, format!("Removed route {domain}")),
                                Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                            }
                        } else if let Some(port) = attached_port(&snapshot) {
                            let _ = reqwest::Client::new()
                                .delete(format!("http://127.0.0.1:{port}/__hostmagic/api/routes"))
                                .json(&json!({ "domain": domain, "projectName": project_name }))
                                .send()
                                .await;
                            push_toast_shared(&snapshot, NotificationKind::Info, format!("Removed route {domain}"));
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::OpenIde { ide_id, project_name: _, path } => {
                        let res = launch_ide(&ide_id, Path::new(&path));
                        push_toast_shared(
                            &snapshot,
                            if res.success { NotificationKind::Success } else { NotificationKind::Error },
                            res.message,
                        );
                    }
                    AppCommand::ToggleAutostart(enable) => {
                        let res = if enable { enable_autostart() } else { disable_autostart() };
                        match res {
                            Ok(()) => push_toast_shared(&snapshot, NotificationKind::Success, if enable { "Boot autostart enabled." } else { "Boot autostart disabled." }),
                            Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e),
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::OpenHostsFile => {
                        if let Err(e) = open_hosts_file(None, None) {
                            push_toast_shared(&snapshot, NotificationKind::Error, e.to_string());
                        }
                    }
                    AppCommand::FlushDnsAndSync => {
                        let mut ok = ensure_system_hosts_entry(true).await.is_ok();
                        for p in get_known_projects() {
                            let domains: Vec<String> = p.services.iter().map(|s| s.domain.clone()).collect();
                            if !domains.is_empty() && sync_hosts_block(&p.name, &domains, true).await.is_err() {
                                ok = false;
                            }
                        }
                        for cr in load_custom_routes() {
                            if sync_hosts_block(&cr.project_name, &[cr.domain], true).await.is_err() {
                                ok = false;
                            }
                        }
                        let _ = flush_dns_cache().await;
                        push_toast_shared(
                            &snapshot,
                            if ok { NotificationKind::Success } else { NotificationKind::Warn },
                            if ok { "Synced system hosts & flushed DNS cache." } else { "Flushed DNS cache (some hosts edits declined)." },
                        );
                    }
                    AppCommand::SetupPort80Privilege => {
                        #[cfg(target_os = "linux")]
                        {
                            if let Ok(exe) = std::env::current_exe() {
                                match setup_linux_setcap(&exe).await {
                                    Ok(()) => {
                                        if let Some(old) = primary_gw.take() {
                                            old.stop().await;
                                        }
                                        let s = load_app_settings();
                                        if let Ok((gw, bp, pf)) = start_primary_gateway(80, s.oauth_port, ctrl_port, log_store.clone()).await {
                                            pfctl_active = pf;
                                            primary_gw = Some(gw);
                                            if let Ok(mut g) = snapshot.write() {
                                                g.mode = GatewayMode::Primary { port: bp, oauth_port: s.oauth_port, pfctl_active: pf };
                                            }
                                            push_toast_shared(&snapshot, NotificationKind::Success, "Port 80 capability granted and gateway rebound to :80.");
                                        }
                                    }
                                    Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                                }
                            }
                        }
                        #[cfg(target_os = "macos")]
                        {
                            let internal = match snapshot.read().unwrap().mode {
                                GatewayMode::Primary { port, .. } => port,
                                _ => 18080,
                            };
                            match enable_macos_pfctl_redirect(internal).await {
                                Ok(()) => {
                                    pfctl_active = true;
                                    let s = load_app_settings();
                                    publish_gateway_runtime(&get_registry_dir(), internal, s.oauth_port, "app", true);
                                    if let Ok(mut g) = snapshot.write() {
                                        g.mode = GatewayMode::Primary { port: internal, oauth_port: s.oauth_port, pfctl_active: true };
                                    }
                                    push_toast_shared(&snapshot, NotificationKind::Success, format!("Port 80 forwarding active (:80 -> :{internal})."));
                                }
                                Err(e) => push_toast_shared(&snapshot, NotificationKind::Error, e.to_string()),
                            }
                        }
                        #[cfg(target_os = "windows")]
                        {
                            // Direct bind is supported on Windows when port 80 is free.
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::SaveAppSettings(new_settings) => {
                        let old_settings = load_app_settings();
                        if let Err(e) = save_app_settings(&new_settings) {
                            push_toast_shared(&snapshot, NotificationKind::Error, e.to_string());
                        } else {
                            let debug_target_changed = old_settings.debug_mode
                                != new_settings.debug_mode
                                || old_settings.debug_tunnel_target
                                    != new_settings.debug_tunnel_target;
                            if debug_target_changed {
                                tunnel_manager.stop_all().await;
                                if let Ok(mut g) = snapshot.write() {
                                    g.tunnels.clear();
                                }
                                if let Some(ref gw) = primary_gw {
                                    let project_names: Vec<String> = snapshot
                                        .read()
                                        .map(|g| {
                                            g.projects.iter().map(|p| p.name.clone()).collect()
                                        })
                                        .unwrap_or_default();
                                    for name in project_names {
                                        gw.set_project_tunnel_env(&name, None);
                                    }
                                }
                            }
                            let ports_changed = old_settings.gateway_port != new_settings.gateway_port
                                || old_settings.oauth_port != new_settings.oauth_port;
                            if ports_changed && primary_gw.is_some() {
                                if let Some(old_gw) = primary_gw.take() {
                                    old_gw.stop().await;
                                }
                                match start_primary_gateway(new_settings.gateway_port, new_settings.oauth_port, ctrl_port, log_store.clone()).await {
                                    Ok((gw, bp, pf)) => {
                                        pfctl_active = pf;
                                        primary_gw = Some(gw);
                                        if let Ok(mut g) = snapshot.write() {
                                            g.mode = GatewayMode::Primary { port: bp, oauth_port: new_settings.oauth_port, pfctl_active: pf };
                                        }
                                        push_toast_shared(&snapshot, NotificationKind::Success, format!("Preferences saved; Gateway bound to :{bp}."));
                                    }
                                    Err(e) => {
                                        let _ = save_app_settings(&old_settings);
                                        if let Ok((gw, bp, pf)) = start_primary_gateway(old_settings.gateway_port, old_settings.oauth_port, ctrl_port, log_store.clone()).await {
                                            primary_gw = Some(gw);
                                            if let Ok(mut g) = snapshot.write() {
                                                g.mode = GatewayMode::Primary { port: bp, oauth_port: old_settings.oauth_port, pfctl_active: pf };
                                            }
                                        }
                                        push_toast_shared(&snapshot, NotificationKind::Error, format!("Rebind failed ({e}); restored old ports."));
                                    }
                                }
                            } else {
                                push_toast_shared(&snapshot, NotificationKind::Success, "Preferences saved.");
                            }
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::SelectLogTarget(target) => {
                        if let Ok(mut g) = snapshot.write() {
                            g.active_log_target = target.clone();
                            g.active_logs.clear();
                        }
                        refresh_snapshot_state(&snapshot, &primary_gw).await;
                    }
                    AppCommand::ClearLogs(target) => {
                        log_store.clear(Some(&target));
                        if let Ok(mut g) = snapshot.write() {
                            g.active_logs.clear();
                        }
                    }
                    AppCommand::CheckForUpdates { manual } => {
                        spawn_update_check(snapshot.clone(), ctx.clone(), manual);
                    }
                    AppCommand::DownloadAndInstallUpdate(update) => {
                        spawn_update_download(
                            snapshot.clone(),
                            cmd_tx.clone(),
                            ctx.clone(),
                            update,
                        );
                    }
                    AppCommand::ApplyDownloadedUpdate { path, update } => {
                        if update.install_kind == UpdateInstallKind::ManualDownload {
                            match launch_verified_installer(
                                &path,
                                update.install_kind,
                                &update.html_url,
                            ) {
                                Ok(()) => {
                                    push_toast_shared(
                                        &snapshot,
                                        NotificationKind::Success,
                                        format!(
                                            "Verified v{} downloaded to updates folder.",
                                            update.version
                                        ),
                                    );
                                    if let Ok(mut g) = snapshot.write() {
                                        g.update_state = UpdateState::Available(update);
                                    }
                                }
                                Err(e) => {
                                    if let Ok(mut g) = snapshot.write() {
                                        g.update_state = UpdateState::Error(format!("{e:#}"));
                                    }
                                }
                            }
                        } else {
                            if let Ok(mut g) = snapshot.write() {
                                g.update_state = UpdateState::Installing {
                                    version: update.version.clone(),
                                };
                            }
                            ctx.request_repaint();
                            shutdown_gateway_for_exit(&mut primary_gw, pfctl_active).await;
                            match launch_verified_installer(
                                &path,
                                update.install_kind,
                                &update.html_url,
                            ) {
                                Ok(()) => {
                                    push_toast_shared(
                                        &snapshot,
                                        NotificationKind::Info,
                                        format!(
                                            "Installing Hostmagic v{} and restarting...",
                                            update.version
                                        ),
                                    );
                                    if let Ok(mut g) = snapshot.write() {
                                        g.quit_ready = true;
                                    }
                                    ctx.request_repaint();
                                    break;
                                }
                                Err(e) => {
                                    let msg = format!("{e:#}");
                                    if let Ok(mut g) = snapshot.write() {
                                        g.update_state = UpdateState::Error(msg.clone());
                                    }
                                    push_toast_shared(
                                        &snapshot,
                                        NotificationKind::Error,
                                        format!("Installer launch failed: {msg}"),
                                    );
                                }
                            }
                        }
                    }
                    AppCommand::StartCloudLogin => {
                        let endpoints = snapshot
                            .read()
                            .map(|g| CloudEndpoints::from_settings(&g.settings))
                            .unwrap_or_else(|_| CloudEndpoints::from_env());
                        let state = generate_login_state();
                        if let Ok(mut guard) = pending_login_state.write() {
                            *guard = Some(state.clone());
                        }
                        if let Ok(mut g) = snapshot.write() {
                            g.cloud_login_in_progress = true;
                        }
                        ctx.request_repaint();

                        match start_loopback_auth_listener(state.clone()).await {
                            Ok((port, rx_code)) => {
                                let login_url = format!(
                                    "{}/auth/desktop?port={}&state={}",
                                    endpoints.auth_web_url, port, state
                                );
                                if let Err(e) = open::that(&login_url) {
                                    if let Ok(mut g) = snapshot.write() {
                                        g.cloud_login_in_progress = false;
                                    }
                                    push_toast_shared(
                                        &snapshot,
                                        NotificationKind::Error,
                                        format!("Could not open browser for sign-in: {e}"),
                                    );
                                } else {
                                    let tx_complete = cmd_tx.clone();
                                    let snap_clone = snapshot.clone();
                                    let ctx_clone = ctx.clone();
                                    let st_clone = state.clone();
                                    tokio::spawn(async move {
                                        match rx_code.await {
                                            Ok(Ok(code)) => {
                                                let _ = tx_complete.send(
                                                    AppCommand::CompleteCloudLoginCode {
                                                        code,
                                                        state: st_clone,
                                                    },
                                                );
                                            }
                                            Ok(Err(err)) => {
                                                if let Ok(mut g) = snap_clone.write() {
                                                    g.cloud_login_in_progress = false;
                                                }
                                                push_toast_shared(
                                                    &snap_clone,
                                                    NotificationKind::Error,
                                                    err.to_string(),
                                                );
                                                ctx_clone.request_repaint();
                                            }
                                            Err(_) => {
                                                if let Ok(mut g) = snap_clone.write() {
                                                    g.cloud_login_in_progress = false;
                                                }
                                                ctx_clone.request_repaint();
                                            }
                                        }
                                    });
                                }
                            }
                            Err(e) => {
                                if let Ok(mut g) = snapshot.write() {
                                    g.cloud_login_in_progress = false;
                                }
                                push_toast_shared(
                                    &snapshot,
                                    NotificationKind::Error,
                                    format!("Sign-in setup failed: {e}"),
                                );
                            }
                        }
                    }
                    AppCommand::CompleteCloudLoginCode { code, state } => {
                        let expected = pending_login_state
                            .write()
                            .ok()
                            .and_then(|mut g| g.take());
                        if expected.as_deref() != Some(state.as_str()) {
                            if let Ok(mut g) = snapshot.write() {
                                g.cloud_login_in_progress = false;
                            }
                            push_toast_shared(
                                &snapshot,
                                NotificationKind::Error,
                                "Desktop sign-in state mismatch or expired.",
                            );
                        } else {
                            let endpoints = snapshot
                                .read()
                                .map(|g| CloudEndpoints::from_settings(&g.settings))
                                .unwrap_or_else(|_| CloudEndpoints::from_env());
                            match TunnelApiClient::new(&endpoints.api_base_url) {
                                Ok(client) => match client.exchange_desktop_code(&code).await {
                                    Ok(resp) => {
                                        let session = DesktopAuthSession {
                                            access_token: resp.access_token,
                                            expires_at: resp.expires_at,
                                            user_email: resp.user.email.clone(),
                                            user_name: resp.user.name,
                                        };
                                        let _ = save_auth_session(&session);
                                        if let Ok(mut g) = snapshot.write() {
                                            g.cloud_auth = Some(session);
                                            g.cloud_login_in_progress = false;
                                        }
                                        push_toast_shared(
                                            &snapshot,
                                            NotificationKind::Success,
                                            format!("Signed in as {}.", resp.user.email),
                                        );
                                    }
                                    Err(e) => {
                                        if let Ok(mut g) = snapshot.write() {
                                            g.cloud_login_in_progress = false;
                                        }
                                        push_toast_shared(
                                            &snapshot,
                                            NotificationKind::Error,
                                            format!("Sign-in failed: {e}"),
                                        );
                                    }
                                },
                                Err(e) => {
                                    if let Ok(mut g) = snapshot.write() {
                                        g.cloud_login_in_progress = false;
                                    }
                                    push_toast_shared(
                                        &snapshot,
                                        NotificationKind::Error,
                                        e.to_string(),
                                    );
                                }
                            }
                        }
                    }
                    AppCommand::SignOutCloud => {
                        tunnel_manager.stop_all().await;
                        let _ = clear_auth_session();
                        if let Ok(mut g) = snapshot.write() {
                            g.cloud_auth = None;
                            g.cloud_login_in_progress = false;
                            g.tunnels.clear();
                        }
                        push_toast_shared(
                            &snapshot,
                            NotificationKind::Info,
                            "Signed out of HostMagic Cloud.",
                        );
                    }
                    AppCommand::StartTunnel {
                        project_name,
                        desired_slug,
                    } => {
                        let key = project_name.trim().to_ascii_lowercase();
                        let auth = snapshot.read().ok().and_then(|g| g.cloud_auth.clone());
                        let Some(session) = auth else {
                            push_toast_shared(
                                &snapshot,
                                NotificationKind::Warn,
                                "Sign in with Google first to create a public tunnel.",
                            );
                            ctx.request_repaint();
                            continue;
                        };

                        let proj_info = snapshot.read().ok().and_then(|g| {
                            g.projects
                                .iter()
                                .find(|p| p.name.eq_ignore_ascii_case(&project_name))
                                .cloned()
                        });
                        let Some(proj) = proj_info else {
                            push_toast_shared(
                                &snapshot,
                                NotificationKind::Error,
                                format!("Project {project_name} not found."),
                            );
                            ctx.request_repaint();
                            continue;
                        };

                        let target_port = proj
                            .services
                            .iter()
                            .find(|s| s.service_type == ServiceType::Frontend)
                            .or_else(|| proj.services.first())
                            .and_then(|s| s.live_port.or(s.port));
                        let Some(local_port) = target_port else {
                            push_toast_shared(
                                &snapshot,
                                NotificationKind::Error,
                                format!("No active port found for {project_name}."),
                            );
                            ctx.request_repaint();
                            continue;
                        };

                        if let Ok(mut g) = snapshot.write() {
                            g.tunnels.insert(key.clone(), TunnelState::Connecting);
                        }
                        ctx.request_repaint();

                        let tm = tunnel_manager.clone();
                        let snap_cb = snapshot.clone();
                        let ctx_cb = ctx.clone();
                        let gw_opt = primary_gw.clone();
                        let (endpoints, debug_mode) = snapshot
                            .read()
                            .map(|g| (CloudEndpoints::from_settings(&g.settings), g.settings.debug_mode))
                            .unwrap_or_else(|_| (CloudEndpoints::from_env(), false));
                        let proj_name_owned = proj.name.clone();
                        let proj_path = PathBuf::from(&proj.path);

                        tokio::spawn(async move {
                            let snap_inner = snap_cb.clone();
                            let ctx_inner = ctx_cb.clone();
                            let key_inner = key.clone();

                            let res = tm
                                .start_tunnel(
                                    StartTunnelRequest {
                                        app_id: &key,
                                        app_name: &proj_name_owned,
                                        project_path: &proj_path,
                                        local_port,
                                        desired_slug: desired_slug.as_deref(),
                                        bearer_token: &session.access_token,
                                        api_base_url: &endpoints.api_base_url,
                                        force_api_base_for_public_urls: debug_mode,
                                    },
                                    move |st| {
                                        if let Ok(mut g) = snap_inner.write() {
                                            g.tunnels.insert(key_inner.clone(), st);
                                        }
                                        ctx_inner.request_repaint();
                                    },
                                )
                                .await;

                            match res {
                                Ok(TunnelState::Connected {
                                    public_url,
                                    ..
                                }) => {
                                    if let Some(ref gw) = gw_opt {
                                        let oauth_envs = tunnel_oauth_env_vars(&public_url);
                                        gw.set_project_tunnel_env(
                                            &proj_name_owned,
                                            Some(oauth_envs),
                                        );
                                        let _ = gw
                                            .start_project_by_name_or_path(&proj_name_owned)
                                            .await;
                                    }
                                    push_toast_shared(
                                        &snap_cb,
                                        NotificationKind::Success,
                                        format!("Tunnel live at {public_url}"),
                                    );
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    let msg = format!("{e:#}");
                                    if let Ok(mut g) = snap_cb.write() {
                                        g.tunnels
                                            .insert(key.clone(), TunnelState::Error(msg.clone()));
                                    }
                                    push_toast_shared(
                                        &snap_cb,
                                        NotificationKind::Error,
                                        format!("Tunnel error: {msg}"),
                                    );
                                }
                            }
                            ctx_cb.request_repaint();
                        });
                    }
                    AppCommand::StopTunnel { project_name } => {
                        let key = project_name.trim().to_ascii_lowercase();
                        let _ = tunnel_manager.stop_tunnel(&key).await;
                        if let Ok(mut g) = snapshot.write() {
                            g.tunnels.insert(key, TunnelState::Idle);
                        }
                        if let Some(ref gw) = primary_gw {
                            gw.set_project_tunnel_env(&project_name, None);
                            let is_running = snapshot.read().ok().is_some_and(|g| {
                                g.projects.iter().any(|p| {
                                    p.name.eq_ignore_ascii_case(&project_name)
                                        && p.status == "running"
                                })
                            });
                            if is_running {
                                let _ = gw.start_project_by_name_or_path(&project_name).await;
                            }
                        }
                        push_toast_shared(
                            &snapshot,
                            NotificationKind::Info,
                            format!("Tunnel stopped for {project_name}."),
                        );
                    }
                    AppCommand::Shutdown => {
                        tunnel_manager.stop_all().await;
                        shutdown_gateway_for_exit(&mut primary_gw, pfctl_active).await;
                        if let Ok(mut g) = snapshot.write() {
                            g.quit_ready = true;
                        }
                        ctx.request_repaint();
                        break;
                    }
                }
                ctx.request_repaint();
            }
        }
    }
}

pub fn make_custom_route_entry(
    project_name: &str,
    service_name: &str,
    domain: &str,
    target_port: u16,
    service_type: &str,
) -> CustomRouteEntry {
    CustomRouteEntry {
        project_name: project_name.trim().to_string(),
        service_name: service_name.trim().to_string(),
        domain: domain.trim().to_ascii_lowercase(),
        target_port,
        service_type: service_type.trim().to_string(),
        created_at: now_millis(),
    }
}
