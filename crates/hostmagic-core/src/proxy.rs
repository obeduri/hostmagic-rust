use crate::HOSTMAGIC_VERSION;
use crate::autostart::{
    disable_autostart, enable_autostart, get_autostart_status, is_autostart_enabled,
};
use crate::detector::detect_services;
use crate::hosts::{
    HOSTMAGIC_SETTINGS_DOMAIN, clear_hosts_block, ensure_system_hosts_entry, sync_hosts_block,
};
use crate::ide::{launch_ide, supported_ides};
use crate::port::allocate_unique_ports;
use crate::port_killer::{
    check_and_clean_next_lock, free_port_if_occupied, signal_process_gracefully,
};
use crate::process::{
    LogEvent, LogStore, ProcessManager, ProcessManagerOptions,
    build_service_runtime_infos_with_overrides,
};
use crate::registry::{
    delete_custom_route_in, get_known_projects_with, load_app_settings_in, load_custom_routes_in,
    load_registry_in, now_millis, read_app_lock_in, read_gateway_runtime_in,
    register_project_in_dir, remove_gateway_runtime_in, save_registry_in,
    set_project_autostart_in_dir, unregister_project_in_dir, upsert_custom_route_in,
    write_gateway_runtime_in,
};
use crate::types::{
    CustomRouteEntry, DashboardProjectInfo, DashboardServiceInfo, GatewayRuntimeInfo,
    HostmagicConfig, ProjectRegistration, ProxyRoute, ServiceConfig, ServiceType,
};
use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::header::{HOST, HeaderName, HeaderValue, LOCATION, SET_COOKIE, UPGRADE};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, RwLock as AsyncRwLock};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;
use url::Url;

type RespBody = BoxBody<Bytes, Infallible>;

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub port: u16,
    pub oauth_port: u16,
    pub registry_dir: PathBuf,
    pub sync_hosts_on_route_change: bool,
    pub show_project_logs: bool,
    pub focus_app_port: Option<u16>,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            port: 80,
            oauth_port: 3000,
            registry_dir: crate::registry::get_registry_dir(),
            sync_hosts_on_route_change: true,
            show_project_logs: false,
            focus_app_port: None,
        }
    }
}

#[derive(Clone)]
struct OAuthStateEntry {
    domain: String,
    cookies: Vec<String>,
    created_at: Instant,
}

struct GatewayState {
    config: GatewayConfig,
    routes: RwLock<HashMap<String, u16>>,
    projects: RwLock<HashMap<String, ProjectRegistration>>,
    process_managers: AsyncRwLock<HashMap<String, Arc<ProcessManager>>>,
    log_store: LogStore,
    oauth_state_cache: Mutex<HashMap<String, OAuthStateEntry>>,
    active_localhost_target: RwLock<Option<String>>,
    last_oauth_domain: RwLock<Option<String>>,
    last_active_domain: RwLock<Option<String>>,
    last_active_project: RwLock<Option<String>>,
    tunnel_env_overrides: RwLock<HashMap<String, HashMap<String, String>>>,
    http_client: Client<HttpConnector, Incoming>,
    shutdown_notify: Notify,
}

pub struct GatewayHandle {
    state: Arc<GatewayState>,
    proxy_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    oauth_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

fn full_body(bytes: impl Into<Bytes>) -> RespBody {
    Full::new(bytes.into())
        .map_err(|never| match never {})
        .boxed()
}

fn json_response(status: StatusCode, val: Value) -> Response<RespBody> {
    Response::builder()
        .status(status)
        .header("Content-Type", "application/json")
        .body(full_body(val.to_string()))
        .unwrap()
}

fn html_response(status: StatusCode, html: String) -> Response<RespBody> {
    Response::builder()
        .status(status)
        .header("Content-Type", "text/html; charset=utf-8")
        .body(full_body(html))
        .unwrap()
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}

fn render_oauth_redirect_html(target_url: &str, target_domain: &str) -> String {
    let safe_domain = escape_html(target_domain);
    let target_json = serde_json::to_string(target_url).unwrap_or_else(|_| "\"/\"".into());
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>OAuth Bridge Redirect</title>
  <style>
    body{{margin:0;min-height:100dvh;display:flex;align-items:center;justify-content:center;padding:24px;background:#f4f3ee;color:#0a0a0a;font-family:system-ui,-apple-system,sans-serif;}}
    .card{{background:#ffffff;border:2px solid #66665f;padding:20px 24px;max-width:460px;width:100%;}}
    .tag{{display:inline-block;background:#d93200;color:#fff;font-weight:700;font-size:11px;padding:2px 7px;margin-bottom:10px;font-family:monospace;}}
    p{{margin:0;font-size:14px;font-family:monospace;}}
    @media(prefers-color-scheme:dark){{body{{background:#000;color:#f4f3ee;}}.card{{background:#0b0b0a;border-color:#161616;}}.tag{{background:#e03a0a;}}}}
  </style>
  <script>
    var target = {target_json};
    if (window.location.hash) {{
      window.location.replace(target + window.location.hash);
    }} else {{
      window.location.replace(target);
    }}
  </script>
</head>
<body>
  <div class="card">
    <div class="tag">OAUTH 2.0 BRIDGE</div>
    <p>Redirecting to {safe_domain}...</p>
  </div>
</body>
</html>"#
    )
}

fn render_gateway_status_html(port: u16, oauth_port: u16, routes_count: usize) -> String {
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Hostmagic Gateway Status</title>
  <style>
    :root {{ --bg:#f4f3ee; --surface:#ffffff; --ink:#0a0a0a; --muted:#4a4a45; --border:#66665f; --accent:#d93200; }}
    @media (prefers-color-scheme: dark) {{ :root {{ --bg:#000000; --surface:#0b0b0a; --ink:#f4f3ee; --muted:#c2c0b6; --border:#161616; --accent:#e03a0a; }} }}
    * {{ box-sizing:border-box; margin:0; padding:0; }}
    body {{ font-family:system-ui,-apple-system,sans-serif; min-height:100dvh; display:flex; align-items:center; justify-content:center; padding:24px; background:var(--bg); color:var(--ink); }}
    .ledger {{ width:100%; max-width:560px; background:var(--surface); border:2px solid var(--border); }}
    .head {{ padding:14px 20px; border-bottom:2px solid var(--border); display:flex; align-items:center; justify-content:space-between; }}
    .brand {{ font-weight:800; font-size:15px; display:flex; align-items:center; gap:8px; }}
    .mark {{ width:22px; height:22px; background:var(--accent); color:#fff; display:inline-grid; place-items:center; font-weight:800; font-size:13px; border:1px solid var(--border); }}
    .stamp {{ font-family:monospace; font-size:11px; font-weight:700; color:var(--accent); }}
    .body {{ padding:24px 20px; }}
    h1 {{ font-size:19px; font-weight:800; margin-bottom:10px; }}
    p {{ font-size:14px; color:var(--muted); line-height:1.5; margin-bottom:16px; }}
    .meta {{ font-family:monospace; font-size:13px; padding:10px 12px; border:1px solid var(--border); margin-bottom:16px; }}
    .btn {{ display:inline-block; background:var(--ink); color:var(--surface); text-decoration:none; padding:10px 16px; font-weight:700; font-size:13px; border:2px solid var(--border); }}
  </style>
</head>
<body>
  <div class="ledger">
    <div class="head">
      <div class="brand"><span class="mark">H</span><span>Hostmagic Gateway</span></div>
      <span class="stamp">NATIVE RUST &middot; :{port}</span>
    </div>
    <div class="body">
      <h1>Desktop Control Center</h1>
      <p>Hostmagic runs as a native desktop application. Open the Hostmagic Desktop App to manage projects, live logs, custom routes, and preferences.</p>
      <div class="meta">Gateway: :{port} &middot; OAuth Bridge: :{oauth_port} &middot; Active Routes: {routes_count}</div>
      <a class="btn" href="hostmagic://open" onclick="fetch('/__hostmagic/focus', {{method:'POST'}}).catch(function(){{}});">Open Hostmagic Desktop App</a>
    </div>
  </div>
</body>
</html>"#
    )
}

fn render_service_starting_html(host: &str, target_port: Option<u16>) -> String {
    let safe_host = escape_html(host);
    let port_str = target_port
        .map(|p| p.to_string())
        .unwrap_or_else(|| "unknown".into());
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Hostmagic - Service Starting</title>
  <style>
    :root {{ --bg:#f4f3ee; --surface:#ffffff; --ink:#0a0a0a; --muted:#4a4a45; --border:#66665f; --accent:#d93200; }}
    @media (prefers-color-scheme: dark) {{ :root {{ --bg:#000000; --surface:#0b0b0a; --ink:#f4f3ee; --muted:#c2c0b6; --border:#161616; --accent:#e03a0a; }} }}
    * {{ box-sizing:border-box; margin:0; padding:0; }}
    body {{ font-family:system-ui,-apple-system,sans-serif; min-height:100dvh; display:flex; align-items:center; justify-content:center; padding:24px; background:var(--bg); color:var(--ink); }}
    .ledger {{ width:100%; max-width:540px; background:var(--surface); border:2px solid var(--border); }}
    .head {{ padding:14px 20px; border-bottom:2px solid var(--border); display:flex; align-items:center; justify-content:space-between; }}
    .brand {{ font-weight:800; font-size:15px; display:flex; align-items:center; gap:8px; }}
    .mark {{ width:22px; height:22px; background:var(--accent); color:#fff; display:inline-grid; place-items:center; font-weight:800; font-size:13px; border:1px solid var(--border); }}
    .stamp {{ font-family:monospace; font-size:11px; font-weight:700; color:var(--accent); }}
    .body {{ padding:24px 20px; }}
    h1 {{ font-family:monospace; font-size:20px; font-weight:700; margin-bottom:10px; }}
    p {{ font-size:14px; color:var(--muted); line-height:1.5; }}
  </style>
</head>
<body>
  <div class="ledger">
    <div class="head">
      <div class="brand"><span class="mark">H</span><span>Hostmagic Gateway</span></div>
      <span class="stamp">503 &middot; STARTING</span>
    </div>
    <div class="body">
      <h1>{safe_host}</h1>
      <p>Upstream service is starting up on internal port <code>:{port_str}</code>. Refresh in a few seconds.</p>
    </div>
  </div>
</body>
</html>"#
    )
}

fn render_not_found_html(raw_host: &str) -> String {
    let clean_host = raw_host.split(':').next().unwrap_or(raw_host).trim();
    let safe_host = escape_html(clean_host);
    let deep_link = format!(
        "hostmagic://open?domain={}",
        url::form_urlencoded::byte_serialize(clean_host.as_bytes()).collect::<String>()
    );
    let safe_link = escape_html(&deep_link);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Hostmagic - Route Inactive</title>
  <style>
    :root {{ --bg:#f4f3ee; --surface:#ffffff; --ink:#0a0a0a; --muted:#4a4a45; --border:#66665f; --accent:#d93200; }}
    @media (prefers-color-scheme: dark) {{ :root {{ --bg:#000000; --surface:#0b0b0a; --ink:#f4f3ee; --muted:#c2c0b6; --border:#161616; --accent:#e03a0a; }} }}
    * {{ box-sizing:border-box; margin:0; padding:0; }}
    body {{ font-family:system-ui,-apple-system,sans-serif; min-height:100dvh; display:flex; align-items:center; justify-content:center; padding:24px; background:var(--bg); color:var(--ink); }}
    .ledger {{ width:100%; max-width:560px; background:var(--surface); border:2px solid var(--border); }}
    .head {{ padding:14px 20px; border-bottom:2px solid var(--border); display:flex; align-items:center; justify-content:space-between; }}
    .brand {{ font-weight:800; font-size:15px; display:flex; align-items:center; gap:8px; }}
    .mark {{ width:22px; height:22px; background:var(--accent); color:#fff; display:inline-grid; place-items:center; font-weight:800; font-size:13px; border:1px solid var(--border); }}
    .stamp {{ font-family:monospace; font-size:11px; font-weight:700; color:var(--accent); }}
    .body {{ padding:24px 20px; }}
    h1 {{ font-family:monospace; font-size:20px; font-weight:700; margin-bottom:10px; }}
    p {{ font-size:14px; color:var(--muted); line-height:1.5; margin-bottom:16px; }}
    .btn {{ display:inline-block; background:var(--ink); color:var(--surface); text-decoration:none; padding:10px 16px; font-weight:700; font-size:13px; border:2px solid var(--border); }}
  </style>
</head>
<body>
  <div class="ledger">
    <div class="head">
      <div class="brand"><span class="mark">H</span><span>Hostmagic Gateway</span></div>
      <span class="stamp">404 &middot; ROUTE INACTIVE</span>
    </div>
    <div class="body">
      <h1>{safe_host}</h1>
      <p>No service is currently routing traffic for <code>{safe_host}</code>. Start the project from the Hostmagic Desktop App or run <code>hm dev</code> in your project directory.</p>
      <a class="btn" href="{safe_link}" onclick="fetch('/__hostmagic/focus', {{method:'POST'}}).catch(function(){{}});">Open in Hostmagic Desktop</a>
    </div>
  </div>
</body>
</html>"#
    )
}

fn sanitize_set_cookie(raw: &str) -> String {
    let re_domain = Regex::new(r"(?i);\s*domain=(localhost|127\.0\.0\.1)").unwrap();
    let re_secure = Regex::new(r"(?i);\s*secure").unwrap();
    let re_prefix = Regex::new(r"(?i)^(__Secure-|__Host-)").unwrap();
    let re_cb = Regex::new(r"(?i)next-auth\.callback-url=https(%3A%2F%2Flocalhost)").unwrap();

    let step1 = re_domain.replace_all(raw, "");
    let step2 = re_secure.replace_all(&step1, "");
    let step3 = re_prefix.replace(&step2, "");
    re_cb
        .replace_all(&step3, "next-auth.callback-url=http$1")
        .into_owned()
}

fn sanitize_callback_cookie(raw: &str) -> String {
    let re_domain = Regex::new(r"(?i);\s*domain=[^;]+").unwrap();
    let re_secure = Regex::new(r"(?i);\s*secure").unwrap();
    let re_prefix = Regex::new(r"(?i)^(__Secure-|__Host-)").unwrap();

    let step1 = re_domain.replace_all(raw, "");
    let step2 = re_secure.replace_all(&step1, "");
    re_prefix.replace(&step2, "").into_owned()
}

fn is_auth_path(url: &str) -> bool {
    url.starts_with("/api/auth")
        || url.starts_with("/auth")
        || url.contains("/api/auth/")
        || url.includes_ci("/auth/callback")
        || url.includes_ci("/auth/signin")
}

trait StrContainsCi {
    fn includes_ci(&self, pat: &str) -> bool;
}

impl StrContainsCi for str {
    fn includes_ci(&self, pat: &str) -> bool {
        self.to_ascii_lowercase()
            .contains(&pat.to_ascii_lowercase())
    }
}

fn is_dev_resource_url(url: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "/_next/",
        "/@vite",
        "/__vite",
        "/_astro",
        "/@fs",
        "/@id",
        "/__turbopack",
        "/_remix",
        "/_nuxt",
        "/_app",
        "/__webpack",
    ];
    PREFIXES.iter().any(|p| url.starts_with(p))
        || url.contains("webpack-hmr")
        || url.contains("turbopack-hmr")
        || url.contains("hot-update")
        || url.contains("hmr")
        || url.contains("sockjs-node")
        || url.contains("/ws")
}

fn is_hmr_stream_or_chunk(url: &str, content_type: &str) -> bool {
    url.contains("webpack-hmr")
        || url.contains("turbopack-hmr")
        || url.contains("hot-update")
        || url.contains("/@vite")
        || url.contains("/_next/static/webpack/")
        || content_type.contains("text/event-stream")
}

fn extract_cookie_value(cookie_header: &str, name: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some(rest) = trimmed.strip_prefix(name)
            && let Some(val) = rest.strip_prefix('=')
        {
            return Some(val.trim().to_string());
        }
    }
    None
}

fn replace_url_origin(original: &str, new_origin: &str) -> String {
    let re = Regex::new(r"(?i)^https?://[^/]+").unwrap();
    re.replace(original, new_origin).into_owned()
}

fn ping_focus_app(registry_dir: &Path, explicit_port: Option<u16>, domain: Option<&str>) {
    let port = explicit_port.or_else(|| read_app_lock_in(registry_dir).map(|l| l.control_port));
    if let Some(ctrl_port) = port {
        let payload = if let Some(d) = domain {
            format!("open-domain:{d}\n")
        } else {
            "focus\n".to_string()
        };
        tokio::spawn(async move {
            if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", ctrl_port)).await {
                let _ = stream.write_all(payload.as_bytes()).await;
            }
        });
    }
}

impl GatewayState {
    fn register_route(&self, domain: &str, target_port: u16) {
        if let Ok(mut guard) = self.routes.write() {
            guard.insert(domain.trim().to_ascii_lowercase(), target_port);
        }
    }

    fn register_project(&self, project: ProjectRegistration) {
        self.unregister_project(&project.name);
        for r in &project.routes {
            self.register_route(&r.domain, r.target_port);
        }
        if let Ok(mut guard) = self.projects.write() {
            guard.insert(project.name.clone(), project);
        }
    }

    fn unregister_project(&self, project_name: &str) {
        let target_lower = project_name.to_ascii_lowercase();
        let removed = if let Ok(mut guard) = self.projects.write() {
            let key = guard
                .keys()
                .find(|k| k.to_ascii_lowercase() == target_lower)
                .cloned();
            key.and_then(|k| guard.remove(&k))
        } else {
            None
        };

        if let Some(proj) = removed
            && let Ok(mut r_guard) = self.routes.write()
        {
            for r in proj.routes {
                r_guard.remove(&r.domain.trim().to_ascii_lowercase());
            }
        }
    }

    fn get_default_project_domain(&self) -> Option<String> {
        if let Ok(guard) = self.projects.read() {
            for p in guard.values() {
                if let Some(fe_port) = p.frontend_port
                    && let Some(r) = p.routes.iter().find(|r| r.target_port == fe_port)
                {
                    return Some(r.domain.clone());
                }
                if let Some(r) = p
                    .routes
                    .iter()
                    .find(|r| r.service_type.as_deref() == Some("frontend"))
                {
                    return Some(r.domain.clone());
                }
                if let Some(r) = p.routes.first() {
                    return Some(r.domain.clone());
                }
            }
        }
        self.routes
            .read()
            .ok()
            .and_then(|g| g.keys().next().cloned())
    }

    fn resolve_project_domain(&self, project_name: &str) -> Option<String> {
        let guard = self.projects.read().ok()?;
        let p = guard.get(project_name).or_else(|| {
            guard
                .values()
                .find(|p| p.name.eq_ignore_ascii_case(project_name))
        })?;
        if let Some(fe_port) = p.frontend_port
            && let Some(r) = p.routes.iter().find(|r| r.target_port == fe_port)
        {
            return Some(r.domain.clone());
        }
        if let Some(r) = p
            .routes
            .iter()
            .find(|r| r.service_type.as_deref() == Some("frontend"))
        {
            return Some(r.domain.clone());
        }
        p.routes.first().map(|r| r.domain.clone())
    }

    fn resolve_target_domain(&self, req_url: &str, headers: &hyper::HeaderMap) -> Option<String> {
        let parsed_url = Url::parse(&format!("http://localhost{req_url}")).ok();
        if let Some(ref u) = parsed_url {
            if let Some((_, state)) = u.query_pairs().find(|(k, _)| k == "state")
                && let Ok(mut cache) = self.oauth_state_cache.lock()
                && let Some(item) = cache.get(state.as_ref())
            {
                if item.created_at.elapsed() < Duration::from_secs(300) {
                    return Some(item.domain.clone());
                }
                cache.remove(state.as_ref());
            }
            if let Some((_, proj)) = u.query_pairs().find(|(k, _)| k == "project")
                && let Some(d) = self.resolve_project_domain(proj.as_ref())
            {
                return Some(d);
            }
        }

        let referer = headers
            .get("referer")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let origin = headers
            .get("origin")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if let Ok(guard) = self.projects.read() {
            for p in guard.values() {
                for r in &p.routes {
                    let dl = r.domain.to_ascii_lowercase();
                    if (!referer.is_empty() && referer.contains(&dl))
                        || (!origin.is_empty() && origin.contains(&dl))
                    {
                        return Some(r.domain.clone());
                    }
                }
            }
        }

        if let Ok(guard) = self.last_oauth_domain.read()
            && let Some(ref d) = *guard
            && self
                .routes
                .read()
                .ok()
                .is_some_and(|r| r.contains_key(&d.to_ascii_lowercase()))
        {
            return Some(d.clone());
        }

        if let Ok(guard) = self.last_active_domain.read()
            && let Some(ref d) = *guard
            && self
                .routes
                .read()
                .ok()
                .is_some_and(|r| r.contains_key(&d.to_ascii_lowercase()))
        {
            return Some(d.clone());
        }

        let cookie_hdr = headers
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let target_proj = extract_cookie_value(cookie_hdr, "hostmagic_target").or_else(|| {
            self.active_localhost_target
                .read()
                .ok()
                .and_then(|g| g.clone())
        });
        if let Some(ref name) = target_proj
            && let Some(d) = self.resolve_project_domain(name)
        {
            return Some(d);
        }

        if let Ok(guard) = self.last_active_project.read()
            && let Some(ref p) = *guard
            && let Some(d) = self.resolve_project_domain(p)
        {
            return Some(d);
        }

        self.get_default_project_domain()
    }

    fn resolve_localhost_target(&self, req_url: &str, headers: &hyper::HeaderMap) -> Option<u16> {
        let port_for_project = |p: &ProjectRegistration| -> Option<u16> {
            if let Some(fp) = p.frontend_port {
                return Some(fp);
            }
            if let Some(fr) = p
                .routes
                .iter()
                .find(|r| r.service_type.as_deref() == Some("frontend"))
            {
                return Some(fr.target_port);
            }
            p.routes.first().map(|r| r.target_port)
        };

        if let Ok(parsed) = Url::parse(&format!("http://localhost{req_url}")) {
            if let Some((_, p_val)) = parsed.query_pairs().find(|(k, _)| k == "port")
                && let Ok(port_num) = p_val.parse::<u16>()
            {
                return Some(port_num);
            }
            if let Some((_, proj_name)) = parsed.query_pairs().find(|(k, _)| k == "project")
                && let Ok(guard) = self.projects.read()
                && let Some(p) = guard.get(proj_name.as_ref())
                && let Some(port) = port_for_project(p)
            {
                return Some(port);
            }
        }

        let referer = headers
            .get("referer")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let origin = headers
            .get("origin")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if let Ok(guard) = self.projects.read() {
            for p in guard.values() {
                for r in &p.routes {
                    let dl = r.domain.to_ascii_lowercase();
                    if ((!referer.is_empty() && referer.contains(&dl))
                        || (!origin.is_empty() && origin.contains(&dl)))
                        && let Some(port) = port_for_project(p)
                    {
                        return Some(port);
                    }
                }
            }
        }

        if (req_url.contains("/api/auth") || req_url.contains("/auth/callback"))
            && let Ok(last_d) = self.last_oauth_domain.read()
            && let Some(ref d) = *last_d
            && let Ok(guard) = self.projects.read()
        {
            for p in guard.values() {
                if p.routes.iter().any(|r| r.domain.eq_ignore_ascii_case(d))
                    && let Some(port) = port_for_project(p)
                {
                    return Some(port);
                }
            }
        }

        let cookie_hdr = headers
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if let Some(cookie_target) = extract_cookie_value(cookie_hdr, "hostmagic_target")
            && let Ok(guard) = self.projects.read()
            && let Some(p) = guard.get(&cookie_target)
            && let Some(port) = port_for_project(p)
        {
            return Some(port);
        }

        if let Ok(active_t) = self.active_localhost_target.read()
            && let Some(ref name) = *active_t
            && let Ok(guard) = self.projects.read()
            && let Some(p) = guard.get(name)
            && let Some(port) = port_for_project(p)
        {
            return Some(port);
        }

        if let Ok(last_p) = self.last_active_project.read()
            && let Some(ref name) = *last_p
            && let Ok(guard) = self.projects.read()
            && let Some(p) = guard.get(name)
            && let Some(port) = port_for_project(p)
        {
            return Some(port);
        }

        if let Ok(guard) = self.projects.read()
            && guard.len() == 1
            && let Some(p) = guard.values().next()
        {
            return port_for_project(p);
        }

        None
    }

    async fn get_dashboard_projects(&self) -> Vec<DashboardProjectInfo> {
        if self.config.registry_dir == crate::registry::get_registry_dir() {
            let hosts_path = crate::hosts::get_hosts_path();
            let cwd = std::env::current_dir().ok();
            self.get_dashboard_projects_with(Some(&hosts_path), cwd.as_deref())
                .await
        } else {
            self.get_dashboard_projects_with(None, None).await
        }
    }

    async fn get_dashboard_projects_with(
        &self,
        hosts_path: Option<&Path>,
        cwd: Option<&Path>,
    ) -> Vec<DashboardProjectInfo> {
        let known = get_known_projects_with(&self.config.registry_dir, hosts_path, cwd);
        let active_snapshot: Vec<ProjectRegistration> = self
            .projects
            .read()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        let routes_snapshot: HashMap<String, u16> =
            self.routes.read().map(|g| g.clone()).unwrap_or_default();
        let pm_keys: HashSet<String> = self.process_managers.read().await.keys().cloned().collect();

        let mut result = Vec::new();
        let mut processed = HashSet::new();

        for p in known {
            let p_lower = p.name.to_ascii_lowercase();
            processed.insert(p_lower.clone());
            let active = active_snapshot
                .iter()
                .find(|ap| ap.name.eq_ignore_ascii_case(&p.name));
            let is_running = active.is_some();
            let started_by_gateway = pm_keys.contains(&p_lower);

            let services: Vec<DashboardServiceInfo> = p
                .services
                .iter()
                .map(|s| {
                    let live_port = if let Some(ap) = active {
                        ap.routes
                            .iter()
                            .find(|r| r.domain.eq_ignore_ascii_case(&s.domain))
                            .map(|r| r.target_port)
                            .or_else(|| {
                                routes_snapshot.get(&s.domain.to_ascii_lowercase()).copied()
                            })
                            .or(s.port)
                    } else {
                        s.port
                    };
                    DashboardServiceInfo {
                        name: s.name.clone(),
                        path: s.path.clone(),
                        service_type: s.service_type,
                        domain: s.domain.clone(),
                        command: s.command.clone(),
                        port_env_var: s.port_env_var.clone(),
                        port: s.port,
                        custom_env: s.custom_env.clone(),
                        url: format!("http://{}", s.domain),
                        live_port,
                    }
                })
                .collect();

            let routes = active.map(|ap| ap.routes.clone()).unwrap_or_else(|| {
                p.services
                    .iter()
                    .map(|s| ProxyRoute {
                        domain: s.domain.clone(),
                        target_port: s.port.unwrap_or(0),
                        service_name: Some(s.name.clone()),
                        service_type: Some(s.service_type.as_str().to_string()),
                    })
                    .collect()
            });

            result.push(DashboardProjectInfo {
                name: p.name,
                path: p.path,
                tld: p.tld.or_else(|| Some("test".into())),
                icon: p.icon,
                color: p.color,
                autostart: p.autostart.unwrap_or(false),
                status: if is_running { "running" } else { "stopped" }.to_string(),
                services,
                routes,
                started_by_gateway,
                owner: active.and_then(|ap| ap.owner.clone()),
                owner_pid: active.and_then(|ap| ap.owner_pid),
            });
        }

        for ap in active_snapshot {
            let p_lower = ap.name.to_ascii_lowercase();
            if processed.contains(&p_lower) || ap.name == "standalone" || ap.name == "custom" {
                continue;
            }
            processed.insert(p_lower.clone());
            let services =
                ap.routes
                    .iter()
                    .map(|r| {
                        let s_type = match r.service_type.as_deref() {
                            Some("frontend") => ServiceType::Frontend,
                            Some("backend") => ServiceType::Backend,
                            _ if ap.frontend_port == Some(r.target_port) => ServiceType::Frontend,
                            _ => ServiceType::Custom,
                        };
                        DashboardServiceInfo {
                            name: r.service_name.clone().unwrap_or_else(|| {
                                r.domain.split('.').next().unwrap_or("app").into()
                            }),
                            path: ".".into(),
                            service_type: s_type,
                            domain: r.domain.clone(),
                            command: "npm run dev".into(),
                            port_env_var: None,
                            port: Some(r.target_port),
                            custom_env: None,
                            url: format!("http://{}", r.domain),
                            live_port: Some(r.target_port),
                        }
                    })
                    .collect();

            result.push(DashboardProjectInfo {
                name: ap.name.clone(),
                path: ap.path.clone().unwrap_or_default(),
                tld: ap
                    .routes
                    .first()
                    .and_then(|r| r.domain.split('.').next_back().map(str::to_string))
                    .or_else(|| Some("test".into())),
                icon: None,
                color: None,
                autostart: false,
                status: "running".into(),
                services,
                routes: ap.routes,
                started_by_gateway: pm_keys.contains(&p_lower),
                owner: ap.owner,
                owner_pid: ap.owner_pid,
            });
        }

        result
    }

    async fn start_project_by_name_or_path(&self, name_or_path: &str) -> Result<String> {
        let known = get_known_projects_with(&self.config.registry_dir, None, None);
        let query = name_or_path.trim().to_ascii_lowercase();
        let resolved_query = crate::canonicalize_clean(name_or_path)
            .unwrap_or_else(|_| PathBuf::from(name_or_path))
            .to_string_lossy()
            .to_ascii_lowercase();

        let target = known.into_iter().find(|p| {
            p.name.to_ascii_lowercase() == query
                || (!p.path.is_empty()
                    && crate::canonicalize_clean(&p.path)
                        .unwrap_or_else(|_| PathBuf::from(&p.path))
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        == resolved_query)
        });

        let project_dir = target
            .as_ref()
            .filter(|p| !p.path.is_empty())
            .map(|p| PathBuf::from(&p.path))
            .unwrap_or_else(|| PathBuf::from(name_or_path));
        let config_path = project_dir.join(".hostmagic.json");
        if !config_path.exists() {
            return Err(anyhow!(
                "Project directory or .hostmagic.json not found for \"{name_or_path}\" at {}",
                project_dir.display()
            ));
        }

        let raw = fs::read_to_string(&config_path)?;
        let mut config: HostmagicConfig = serde_json::from_str(&raw)?;
        if config.services.is_empty() {
            return Err(anyhow!(
                "No services configured in .hostmagic.json for {}",
                config.name
            ));
        }

        let p_key = config.name.to_ascii_lowercase();

        // Stop any existing CLI-owned or gateway-owned instance cleanly
        let _ = self.stop_project_by_name(&config.name).await;

        if self.config.sync_hosts_on_route_change {
            let _ = ensure_system_hosts_entry(true).await;
            let domains: Vec<String> = config.services.iter().map(|s| s.domain.clone()).collect();
            let _ = sync_hosts_block(&config.name, &domains, true).await;
        }

        // Ensure valid dedicated ports
        let mut existing_ports: HashSet<u16> = config
            .services
            .iter()
            .filter_map(|s| s.port)
            .filter(|&p| p >= 1024 && !matches!(p, 3000 | 3001 | 5173))
            .collect();
        let mut needs_save = false;
        for svc in &mut config.services {
            let valid = svc
                .port
                .is_some_and(|p| p >= 1024 && !matches!(p, 3000 | 3001 | 5173));
            if !valid {
                let mut allocated = allocate_unique_ports(1, &[])[0];
                while existing_ports.contains(&allocated) {
                    allocated = allocate_unique_ports(1, &[])[0];
                }
                svc.port = Some(allocated);
                existing_ports.insert(allocated);
                needs_save = true;
            }
        }
        if needs_save {
            let _ = fs::write(&config_path, serde_json::to_string_pretty(&config)?);
        }

        for svc in &config.services {
            let svc_dir = if svc.path.trim().is_empty() || svc.path == "." {
                project_dir.clone()
            } else {
                project_dir.join(&svc.path)
            };
            let _ = check_and_clean_next_lock(&svc_dir, true).await;
            if let Some(p) = svc.port {
                let _ = free_port_if_occupied(p, &svc.name, true).await;
            }
        }

        let tunnel_override = self
            .tunnel_env_overrides
            .read()
            .ok()
            .and_then(|g| g.get(&p_key).cloned());
        let runtimes = build_service_runtime_infos_with_overrides(
            &config,
            self.config.oauth_port,
            tunnel_override.as_ref(),
        );
        let routes: Vec<ProxyRoute> = runtimes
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

        self.register_project(ProjectRegistration {
            name: config.name.clone(),
            routes,
            frontend_port: fe_port,
            owner: Some("gateway".into()),
            owner_pid: Some(std::process::id()),
            path: Some(project_dir.to_string_lossy().to_string()),
        });
        let _ = register_project_in_dir(&self.config.registry_dir, &config, &project_dir);

        let pm = Arc::new(ProcessManager::new(ProcessManagerOptions {
            quiet: !self.config.show_project_logs,
            gateway_port: None,
            log_store: Some(self.log_store.clone()),
        }));
        for info in &runtimes {
            pm.start_service(&project_dir, info, Some(&config.name))
                .await?;
        }
        self.process_managers.write().await.insert(p_key, pm);

        Ok(config.name)
    }

    async fn stop_project_by_name(&self, name: &str) -> Result<String> {
        let p_key = name.trim().to_ascii_lowercase();
        let existing_pm = self.process_managers.write().await.remove(&p_key);
        if let Some(pm) = existing_pm {
            pm.stop_all().await;
        } else {
            // If owned by an external CLI session, signal its PID gracefully
            let cli_pid = self.projects.read().ok().and_then(|g| {
                g.values()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
                    .and_then(|p| {
                        if p.owner.as_deref() == Some("cli") {
                            p.owner_pid
                        } else {
                            None
                        }
                    })
            });
            if let Some(pid) = cli_pid {
                let _ = signal_process_gracefully(pid).await;
            }
        }

        self.unregister_project(name);
        Ok(name.to_string())
    }

    async fn init_project_at_folder(
        &self,
        folder_path: &Path,
        suggested_domain: Option<&str>,
    ) -> Result<String> {
        let resolved =
            crate::canonicalize_clean(folder_path).unwrap_or_else(|_| folder_path.to_path_buf());
        if !resolved.exists() {
            return Err(anyhow!("Directory not found: {}", resolved.display()));
        }
        let cfg_path = resolved.join(".hostmagic.json");
        if cfg_path.exists() {
            let raw = fs::read_to_string(&cfg_path)?;
            let config: HostmagicConfig = serde_json::from_str(&raw)?;
            let _ = register_project_in_dir(&self.config.registry_dir, &config, &resolved);
            if self.config.sync_hosts_on_route_change && !config.services.is_empty() {
                let domains: Vec<String> =
                    config.services.iter().map(|s| s.domain.clone()).collect();
                let _ = sync_hosts_block(&config.name, &domains, true).await;
            }
            return self.start_project_by_name_or_path(&config.name).await;
        }

        let clean_dom =
            suggested_domain.map(|d| d.split(':').next().unwrap_or(d).to_ascii_lowercase());
        let tld = clean_dom
            .as_deref()
            .and_then(|d| d.split('.').next_back())
            .unwrap_or("test")
            .to_string();
        let default_name = clean_dom
            .as_deref()
            .and_then(|d| d.split('.').next())
            .map(str::to_string)
            .unwrap_or_else(|| {
                resolved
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
                    .collect()
            });

        let detected = detect_services(&resolved, &default_name, &tld);
        let mut services = Vec::new();
        if detected.is_empty() {
            let port = allocate_unique_ports(1, &[])[0];
            services.push(ServiceConfig {
                name: "web".into(),
                path: ".".into(),
                service_type: ServiceType::Frontend,
                domain: clean_dom.unwrap_or_else(|| format!("{default_name}.{tld}")),
                command: "npm run dev".into(),
                port_env_var: None,
                port: Some(port),
                custom_env: None,
            });
        } else {
            let ports = allocate_unique_ports(detected.len(), &[]);
            for (i, d) in detected.into_iter().enumerate() {
                let svc_dir = if d.relative_path == "." {
                    resolved.clone()
                } else {
                    resolved.join(&d.relative_path)
                };
                let _ = check_and_clean_next_lock(&svc_dir, true).await;
                let domain = if let Some(ref cd) = clean_dom
                    && (d.service_type == ServiceType::Frontend || i == 0)
                {
                    cd.clone()
                } else {
                    d.suggested_domain
                };
                services.push(ServiceConfig {
                    name: d.name,
                    path: d.relative_path,
                    service_type: d.service_type,
                    domain,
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
            name: default_name.clone(),
            tld: Some(tld),
            autostart: None,
            icon: None,
            color: None,
            services,
        };
        fs::write(&cfg_path, serde_json::to_string_pretty(&config)?)?;
        let _ = register_project_in_dir(&self.config.registry_dir, &config, &resolved);
        if self.config.sync_hosts_on_route_change {
            let domains: Vec<String> = config.services.iter().map(|s| s.domain.clone()).collect();
            let _ = sync_hosts_block(&config.name, &domains, true).await;
        }
        self.start_project_by_name_or_path(&config.name).await
    }

    async fn auto_start_projects(&self) -> Vec<String> {
        let known = get_known_projects_with(&self.config.registry_dir, None, None);
        let mut started = Vec::new();
        for p in known {
            if p.autostart == Some(true)
                && !p.path.is_empty()
                && Path::new(&p.path).exists()
                && self.start_project_by_name_or_path(&p.name).await.is_ok()
            {
                started.push(p.name);
            }
        }
        started
    }
}

async fn read_json_body(req: Request<Incoming>) -> Result<Value> {
    let collected = req.into_body().collect().await?.to_bytes();
    let val = serde_json::from_slice::<Value>(&collected)?;
    Ok(val)
}

fn build_oauth_redirect_response(
    state: &GatewayState,
    method: &Method,
    req_url: &str,
    headers: &hyper::HeaderMap,
    target_domain: &str,
) -> Response<RespBody> {
    let status = if *method == Method::POST {
        StatusCode::TEMPORARY_REDIRECT
    } else {
        StatusCode::FOUND
    };
    let target_url = format!("http://{target_domain}{req_url}");
    let mut builder = Response::builder()
        .status(status)
        .header(LOCATION, &target_url)
        .header("Cache-Control", "no-store, no-cache, must-revalidate")
        .header("Content-Type", "text/html; charset=utf-8");

    if let Ok(parsed) = Url::parse(&format!("http://localhost{req_url}"))
        && let Some((_, st)) = parsed.query_pairs().find(|(k, _)| k == "state")
        && let Ok(cache) = state.oauth_state_cache.lock()
        && let Some(entry) = cache.get(st.as_ref())
    {
        for c in &entry.cookies {
            let clean = sanitize_callback_cookie(c);
            if let Ok(hv) = HeaderValue::from_str(&clean) {
                builder = builder.header(SET_COOKIE, hv);
            }
        }
    }

    if let Some(cookie_hdr) = headers.get("cookie").and_then(|v| v.to_str().ok()) {
        let re_pref = Regex::new(r"(?i)^(__Secure-|__Host-)").unwrap();
        for part in cookie_hdr.split(';') {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("hostmagic_target=") {
                let clean = re_pref.replace(trimmed, "");
                let val = format!("{clean}; Path=/; SameSite=Lax");
                if let Ok(hv) = HeaderValue::from_str(&val) {
                    builder = builder.header(SET_COOKIE, hv);
                }
            }
        }
    }

    builder
        .body(full_body(render_oauth_redirect_html(
            &target_url,
            target_domain,
        )))
        .unwrap()
}

fn rewrite_oauth_location(
    state: &GatewayState,
    raw_host: &str,
    host: &str,
    location: &str,
    resp_cookies: &[String],
) -> Option<String> {
    let bridge_port = state.config.oauth_port;
    let target_domain = if !host.is_empty() && host != "localhost" && host != "127.0.0.1" {
        Some(host.to_string())
    } else {
        state
            .last_oauth_domain
            .read()
            .ok()
            .and_then(|g| g.clone())
            .or_else(|| state.last_active_domain.read().ok().and_then(|g| g.clone()))
            .or_else(|| state.get_default_project_domain())
    };

    // 1. Redirecting back to localhost:<bridge_port> -> rewrite to .test domain
    let base_url = Url::parse(&format!("http://{raw_host}")).ok();
    if let Some(parsed_loc) = base_url
        .as_ref()
        .and_then(|b| b.join(location).ok())
        .or_else(|| Url::parse(location).ok())
    {
        let loc_host = parsed_loc.host_str().unwrap_or("");
        let loc_port = parsed_loc.port();
        let has_client_id = parsed_loc.query_pairs().any(|(k, _)| k == "client_id");
        if (loc_host == "localhost" || loc_host == "127.0.0.1")
            && (loc_port == Some(bridge_port) || loc_port == Some(3000) || loc_port.is_none())
            && !has_client_id
            && let Some(ref td) = target_domain
        {
            let mut rebuilt = format!("http://{td}{}", parsed_loc.path());
            if let Some(q) = parsed_loc.query() {
                rebuilt.push('?');
                rebuilt.push_str(q);
            }
            if let Some(f) = parsed_loc.fragment() {
                rebuilt.push('#');
                rebuilt.push_str(f);
            }
            return Some(rebuilt);
        }
    }

    // 2. Outbound OAuth Authorization URL rewriting
    let is_oauth = location.contains("redirect_uri=")
        || ((location.contains("/oauth")
            || location.contains("/authorize")
            || location.contains("/auth/"))
            && !location.contains("localhost")
            && !location.contains("127.0.0.1"));
    if !is_oauth {
        return None;
    }

    let is_known = state
        .routes
        .read()
        .ok()
        .is_some_and(|r| r.contains_key(host));
    if !host.is_empty()
        && (host.ends_with(".test") || host.ends_with(".local") || is_known)
        && let Ok(mut g) = state.last_oauth_domain.write()
    {
        *g = Some(host.to_string());
    }

    if let Ok(mut parsed) = Url::parse(location) {
        if let Some((_, st)) = parsed.query_pairs().find(|(k, _)| k == "state")
            && let Some(ref td) = target_domain
            && let Ok(mut cache) = state.oauth_state_cache.lock()
        {
            cache.insert(
                st.to_string(),
                OAuthStateEntry {
                    domain: td.clone(),
                    cookies: resp_cookies.to_vec(),
                    created_at: Instant::now(),
                },
            );
        }

        let orig_redirect = parsed
            .query_pairs()
            .find(|(k, _)| k == "redirect_uri")
            .map(|(_, v)| v.to_string());
        if let Some(redir) = orig_redirect {
            let mut rewritten = redir.clone();
            if let Ok(pr) = Url::parse(&redir) {
                let rh = pr.host_str().unwrap_or("").to_ascii_lowercase();
                let route_has = state
                    .routes
                    .read()
                    .ok()
                    .is_some_and(|r| r.contains_key(&rh));
                if rh.ends_with(".test")
                    || rh.ends_with(".local")
                    || route_has
                    || ((rh == "localhost" || rh == "127.0.0.1") && pr.scheme() == "https")
                {
                    let mut out = format!("http://localhost:{bridge_port}{}", pr.path());
                    if let Some(q) = pr.query() {
                        out.push('?');
                        out.push_str(q);
                    }
                    if let Some(f) = pr.fragment() {
                        out.push('#');
                        out.push_str(f);
                    }
                    rewritten = out;
                }
            }
            if rewritten != redir {
                let pairs: Vec<(String, String)> = parsed
                    .query_pairs()
                    .map(|(k, v)| {
                        if k == "redirect_uri" {
                            (k.to_string(), rewritten.clone())
                        } else {
                            (k.to_string(), v.to_string())
                        }
                    })
                    .collect();
                parsed.query_pairs_mut().clear().extend_pairs(pairs);
                return Some(parsed.to_string());
            }
        }
    }

    None
}

async fn handle_websocket_upgrade(
    state: Arc<GatewayState>,
    mut req: Request<Incoming>,
    target_port: u16,
    raw_host: String,
) -> Response<RespBody> {
    let target_url = format!("http://localhost:{target_port}");
    req.headers_mut().insert(
        HeaderName::from_static("x-forwarded-host"),
        HeaderValue::from_str(&raw_host).unwrap_or_else(|_| HeaderValue::from_static("localhost")),
    );
    req.headers_mut().insert(
        HeaderName::from_static("x-forwarded-proto"),
        HeaderValue::from_static("http"),
    );
    if let Some(orig) = req
        .headers()
        .get("origin")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
    {
        if let Ok(hv) = HeaderValue::from_str(&target_url) {
            req.headers_mut().insert("origin", hv);
        } else {
            let _ = orig;
        }
    }
    if req.headers().contains_key("sec-websocket-origin")
        && let Ok(hv) = HeaderValue::from_str(&target_url)
    {
        req.headers_mut().insert("sec-websocket-origin", hv);
    }
    if let Some(orig_ref) = req.headers().get("referer").cloned() {
        req.headers_mut()
            .insert(HeaderName::from_static("x-hostmagic-referer"), orig_ref);
    }
    if let Some(ref_val) = req
        .headers()
        .get("referer")
        .and_then(|v| v.to_str().ok())
        .map(|s| replace_url_origin(s, &target_url))
        && let Ok(hv) = HeaderValue::from_str(&ref_val)
    {
        req.headers_mut().insert("referer", hv);
    }
    req.headers_mut().insert(
        HOST,
        HeaderValue::from_str(&format!("127.0.0.1:{target_port}"))
            .unwrap_or_else(|_| HeaderValue::from_static("127.0.0.1")),
    );

    let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", target_port)).await else {
        return html_response(
            StatusCode::SERVICE_UNAVAILABLE,
            render_service_starting_html(&raw_host, Some(target_port)),
        );
    };

    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let mut raw_req = format!("{} {} HTTP/1.1\r\n", req.method(), path_and_query);
    for (name, val) in req.headers() {
        if let Ok(v) = val.to_str() {
            let titled: String = name
                .as_str()
                .split('-')
                .map(|part| {
                    let mut chars = part.chars();
                    match chars.next() {
                        Some(first) => {
                            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
                        }
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join("-");
            raw_req.push_str(&format!("{titled}: {v}\r\n"));
        }
    }
    raw_req.push_str("\r\n");

    if upstream.write_all(raw_req.as_bytes()).await.is_err() {
        return html_response(
            StatusCode::SERVICE_UNAVAILABLE,
            render_service_starting_html(&raw_host, Some(target_port)),
        );
    }

    // Read upstream 101 response headers
    let mut resp_buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let header_end;
    loop {
        match upstream.read(&mut chunk).await {
            Ok(0) | Err(_) => {
                return html_response(
                    StatusCode::BAD_GATEWAY,
                    render_service_starting_html(&raw_host, Some(target_port)),
                );
            }
            Ok(n) => {
                resp_buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = resp_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
                if resp_buf.len() > 16384 {
                    return html_response(
                        StatusCode::BAD_GATEWAY,
                        render_service_starting_html(&raw_host, Some(target_port)),
                    );
                }
            }
        }
    }

    let head_str = String::from_utf8_lossy(&resp_buf[..header_end]);
    let leftover = resp_buf[header_end..].to_vec();
    let mut lines = head_str.lines();
    let status_line = lines.next().unwrap_or("");
    if !status_line.contains("101") {
        return html_response(
            StatusCode::BAD_GATEWAY,
            render_service_starting_html(&raw_host, Some(target_port)),
        );
    }

    let mut builder = Response::builder().status(StatusCode::SWITCHING_PROTOCOLS);
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            builder = builder.header(k.trim(), v.trim());
        }
    }

    let upgrade = hyper::upgrade::on(req);
    let _ = &state;
    tokio::spawn(async move {
        if let Ok(upgraded) = upgrade.await {
            let mut client_io = TokioIo::new(upgraded);
            if !leftover.is_empty() {
                let _ = client_io.write_all(&leftover).await;
            }
            let _ = tokio::io::copy_bidirectional(&mut client_io, &mut upstream).await;
        }
    });

    builder.body(full_body("")).unwrap()
}

async fn forward_http(
    state: Arc<GatewayState>,
    mut req: Request<Incoming>,
    target_port: u16,
    raw_host: String,
    host: String,
) -> Response<RespBody> {
    if req
        .headers()
        .get(UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
    {
        return handle_websocket_upgrade(state, req, target_port, raw_host).await;
    }

    let url_str = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .to_string();

    if let Some(orig_ref) = req.headers().get("referer").cloned() {
        req.headers_mut()
            .insert(HeaderName::from_static("x-hostmagic-referer"), orig_ref);
    }

    let is_tunnel_path = url_str == "/t" || url_str.starts_with("/t/");
    let is_auth = !is_tunnel_path && is_auth_path(&url_str);
    let is_dev_res = !is_tunnel_path && is_dev_resource_url(&url_str);
    let bridge_host = format!("localhost:{}", state.config.oauth_port);

    if is_auth {
        if let Ok(mut g) = state.last_oauth_domain.write() {
            *g = Some(host.clone());
        }
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-host"),
            HeaderValue::from_str(&bridge_host)
                .unwrap_or_else(|_| HeaderValue::from_static("localhost")),
        );
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-proto"),
            HeaderValue::from_static("http"),
        );
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-port"),
            HeaderValue::from_str(&state.config.oauth_port.to_string())
                .unwrap_or_else(|_| HeaderValue::from_static("3000")),
        );

        if let Some(cookie_str) = req
            .headers()
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            && cookie_str.contains("next-auth.")
            && !cookie_str.contains("__Secure-next-auth.")
        {
            let mirrored: Vec<String> = cookie_str
                .split(';')
                .map(str::trim)
                .filter(|p| p.starts_with("next-auth."))
                .map(|p| format!("__Secure-{p}"))
                .collect();
            if !mirrored.is_empty()
                && let Ok(hv) =
                    HeaderValue::from_str(&format!("{cookie_str}; {}", mirrored.join("; ")))
            {
                req.headers_mut().insert("cookie", hv);
            }
        }

        if req.headers().contains_key("origin")
            && let Ok(hv) = HeaderValue::from_str(&format!("http://{bridge_host}"))
        {
            req.headers_mut().insert("origin", hv);
        }
        if let Some(ref_val) = req
            .headers()
            .get("referer")
            .and_then(|v| v.to_str().ok())
            .map(|s| replace_url_origin(s, &format!("http://{bridge_host}")))
            && let Ok(hv) = HeaderValue::from_str(&ref_val)
        {
            req.headers_mut().insert("referer", hv);
        }
    } else if is_dev_res {
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-host"),
            HeaderValue::from_str(&raw_host)
                .unwrap_or_else(|_| HeaderValue::from_static("localhost")),
        );
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-proto"),
            HeaderValue::from_static("http"),
        );
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-for"),
            HeaderValue::from_static("127.0.0.1"),
        );
        let internal_origin = format!("http://127.0.0.1:{target_port}");
        if req.headers().contains_key("origin")
            && let Ok(hv) = HeaderValue::from_str(&internal_origin)
        {
            req.headers_mut().insert("origin", hv);
        }
        if let Some(ref_val) = req
            .headers()
            .get("referer")
            .and_then(|v| v.to_str().ok())
            .map(|s| replace_url_origin(s, &internal_origin))
            && let Ok(hv) = HeaderValue::from_str(&ref_val)
        {
            req.headers_mut().insert("referer", hv);
        }
    } else {
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-host"),
            HeaderValue::from_str(&raw_host)
                .unwrap_or_else(|_| HeaderValue::from_static("localhost")),
        );
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-proto"),
            HeaderValue::from_static("http"),
        );
        req.headers_mut().insert(
            HeaderName::from_static("x-forwarded-for"),
            HeaderValue::from_static("127.0.0.1"),
        );
    }

    let upstream_uri: hyper::Uri = format!("http://127.0.0.1:{target_port}{url_str}")
        .parse()
        .unwrap_or_else(|_| "http://127.0.0.1/".parse().unwrap());
    *req.uri_mut() = upstream_uri;
    req.headers_mut().insert(
        HOST,
        HeaderValue::from_str(&format!("127.0.0.1:{target_port}"))
            .unwrap_or_else(|_| HeaderValue::from_static("127.0.0.1")),
    );

    let Ok(mut resp) = state.http_client.request(req).await else {
        return html_response(
            StatusCode::SERVICE_UNAVAILABLE,
            render_service_starting_html(&host, Some(target_port)),
        );
    };

    // Extract Set-Cookie headers for OAuth state cache + sanitization
    let raw_cookies: Vec<String> = resp
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_string))
        .collect();

    if let Some(loc) = resp
        .headers()
        .get(LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        && let Some(rewritten_loc) =
            rewrite_oauth_location(&state, &raw_host, &host, &loc, &raw_cookies)
        && let Ok(hv) = HeaderValue::from_str(&rewritten_loc)
    {
        resp.headers_mut().insert(LOCATION, hv);
    }

    if !raw_cookies.is_empty() {
        resp.headers_mut().remove(SET_COOKIE);
        for c in raw_cookies {
            let clean = sanitize_set_cookie(&c);
            if let Ok(hv) = HeaderValue::from_str(&clean) {
                resp.headers_mut().append(SET_COOKIE, hv);
            }
        }
    }

    if let Some(allow_origin) = resp
        .headers()
        .get("access-control-allow-origin")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        && (allow_origin.contains("127.0.0.1") || allow_origin.contains("localhost"))
        && !host.is_empty()
        && host != "localhost"
        && host != "127.0.0.1"
        && let Ok(hv) = HeaderValue::from_str(&format!("http://{host}"))
    {
        resp.headers_mut()
            .insert(HeaderName::from_static("access-control-allow-origin"), hv);
    }

    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    if is_hmr_stream_or_chunk(&url_str, &ct) {
        resp.headers_mut().insert(
            HeaderName::from_static("cache-control"),
            HeaderValue::from_static(
                "no-store, no-cache, must-revalidate, proxy-revalidate, max-age=0",
            ),
        );
        resp.headers_mut().insert(
            HeaderName::from_static("pragma"),
            HeaderValue::from_static("no-cache"),
        );
        resp.headers_mut().insert(
            HeaderName::from_static("expires"),
            HeaderValue::from_static("0"),
        );
        resp.headers_mut().insert(
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        );
    }

    resp.map(|body| body.map_err(|_| unreachable_hyper()).boxed())
}

fn unreachable_hyper() -> Infallible {
    unreachable!()
}

async fn handle_api_request(
    state: Arc<GatewayState>,
    api_path: &str,
    req: Request<Incoming>,
) -> Response<RespBody> {
    let method = req.method().clone();
    let uri_str = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .to_string();

    if api_path == "status" && method == Method::GET {
        let projects: Vec<ProjectRegistration> = state
            .projects
            .read()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        let mut all_routes = Vec::new();
        let mut covered = HashSet::new();
        for p in &projects {
            for r in &p.routes {
                covered.insert(r.domain.to_ascii_lowercase());
                all_routes.push(json!({
                    "domain": r.domain,
                    "targetPort": r.targetPort_u16(),
                    "projectName": p.name,
                    "serviceName": r.service_name.clone().unwrap_or_else(|| r.domain.split('.').next().unwrap_or("app").into()),
                    "type": r.service_type.clone().unwrap_or_else(|| if p.frontend_port == Some(r.target_port) { "frontend".into() } else { "custom".into() })
                }));
            }
        }
        if let Ok(rg) = state.routes.read() {
            for (d, port) in rg.iter() {
                if !covered.contains(&d.to_ascii_lowercase()) {
                    all_routes.push(json!({
                        "domain": d,
                        "targetPort": port,
                        "projectName": "standalone",
                        "serviceName": d.split('.').next().unwrap_or("app"),
                        "type": "custom"
                    }));
                }
            }
        }
        return json_response(
            StatusCode::OK,
            json!({
                "hostmagic": true,
                "version": HOSTMAGIC_VERSION,
                "projects": projects,
                "routes": all_routes
            }),
        );
    }

    if api_path == "logs" && method == Method::GET {
        let target = Url::parse(&format!("http://localhost{uri_str}"))
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "target")
                    .map(|(_, v)| v.to_string())
            })
            .unwrap_or_default();
        let mut logs = state.log_store.get(&target);
        if logs.is_empty() && !target.is_empty() {
            let target_lower = target.trim().to_ascii_lowercase();
            let mut candidates = HashSet::new();
            if let Ok(pg) = state.projects.read()
                && let Some(proj) = pg
                    .values()
                    .find(|p| p.name.eq_ignore_ascii_case(&target_lower))
            {
                for r in &proj.routes {
                    candidates.insert(r.domain.to_ascii_lowercase());
                }
            }
            for p in get_known_projects_with(&state.config.registry_dir, None, None) {
                if p.name.eq_ignore_ascii_case(&target_lower) {
                    for s in p.services {
                        candidates.insert(s.domain.to_ascii_lowercase());
                    }
                }
            }
            if let Some(stripped) = target_lower.strip_suffix(".test") {
                candidates.insert(stripped.to_string());
            } else {
                candidates.insert(format!("{target_lower}.test"));
            }
            for key in candidates {
                let buf = state.log_store.get(&key);
                if !buf.is_empty() {
                    logs.extend(buf);
                }
            }
        }
        return json_response(StatusCode::OK, json!({ "target": target, "logs": logs }));
    }

    if api_path == "logs/stream" && method == Method::GET {
        let target = Url::parse(&format!("http://localhost{uri_str}"))
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "target")
                    .map(|(_, v)| v.to_ascii_lowercase())
            })
            .unwrap_or_default();
        let rx = state.log_store.subscribe();
        let initial = state.log_store.get(&target);
        let init_stream = tokio_stream::iter(initial.into_iter().map(move |line| {
            let data = json!({ "target": target, "line": line }).to_string();
            Ok::<_, Infallible>(Frame::data(Bytes::from(format!("data: {data}\n\n"))))
        }));
        let target_filter = Url::parse(&format!("http://localhost{uri_str}"))
            .ok()
            .and_then(|u| {
                u.query_pairs()
                    .find(|(k, _)| k == "target")
                    .map(|(_, v)| v.to_ascii_lowercase())
            })
            .unwrap_or_default();
        let live_stream = BroadcastStream::new(rx).filter_map(move |msg| match msg {
            Ok(LogEvent { target: t, line }) if target_filter.is_empty() || t == target_filter => {
                let data = json!({ "target": t, "line": line }).to_string();
                Some(Ok::<_, Infallible>(Frame::data(Bytes::from(format!(
                    "data: {data}\n\n"
                )))))
            }
            _ => None,
        });
        let combined = init_stream.chain(live_stream);
        return Response::builder()
            .status(StatusCode::OK)
            .header("Content-Type", "text/event-stream")
            .header("Cache-Control", "no-cache")
            .header("Connection", "keep-alive")
            .body(BodyExt::boxed(StreamBody::new(combined)))
            .unwrap();
    }

    if api_path == "logs/push" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid logs payload" }),
            );
        };
        let lines: Vec<String> = if let Some(arr) = body.get("lines").and_then(|v| v.as_array()) {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        } else if let Some(line) = body.get("line").and_then(|v| v.as_str()) {
            vec![line.to_string()]
        } else {
            Vec::new()
        };
        let targets: Vec<String> = ["target", "domain", "name", "projectName"]
            .iter()
            .filter_map(|k| body.get(k).and_then(|v| v.as_str()).map(str::to_string))
            .collect();
        for t in targets {
            for line in &lines {
                state.log_store.append(&t, line);
            }
        }
        return json_response(
            StatusCode::OK,
            json!({ "success": true, "count": lines.len() }),
        );
    }

    if api_path == "routes" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid route payload" }),
            );
        };
        let domain = body
            .get("domain")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase());
        let port = body
            .get("targetPort")
            .and_then(|v| {
                v.as_u64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
            .map(|p| p as u16);

        let (Some(clean_domain), Some(port_num)) = (domain, port) else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid route payload" }),
            );
        };
        let proj_name = body
            .get("name")
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
            .unwrap_or("custom")
            .trim()
            .to_string();
        let s_name = body
            .get("serviceName")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| clean_domain.split('.').next().unwrap_or("app").to_string());
        let s_type = body
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("custom")
            .trim()
            .to_string();

        state.register_route(&clean_domain, port_num);
        if let Ok(mut pg) = state.projects.write() {
            let proj = pg
                .entry(proj_name.clone())
                .or_insert_with(|| ProjectRegistration {
                    name: proj_name.clone(),
                    routes: Vec::new(),
                    frontend_port: None,
                    owner: Some("gateway".into()),
                    owner_pid: None,
                    path: None,
                });
            proj.routes
                .retain(|r| !r.domain.eq_ignore_ascii_case(&clean_domain));
            proj.routes.push(ProxyRoute {
                domain: clean_domain.clone(),
                target_port: port_num,
                service_name: Some(s_name.clone()),
                service_type: Some(s_type.clone()),
            });
        }

        let _ = upsert_custom_route_in(
            &state.config.registry_dir,
            CustomRouteEntry {
                project_name: proj_name.clone(),
                service_name: s_name,
                domain: clean_domain.clone(),
                target_port: port_num,
                service_type: s_type,
                created_at: now_millis(),
            },
        );

        if state.config.sync_hosts_on_route_change {
            let domains = state
                .projects
                .read()
                .ok()
                .and_then(|g| {
                    g.get(&proj_name).map(|p| {
                        p.routes
                            .iter()
                            .map(|r| r.domain.clone())
                            .collect::<Vec<_>>()
                    })
                })
                .unwrap_or_else(|| vec![clean_domain.clone()]);
            let _ = sync_hosts_block(&proj_name, &domains, true).await;
        }

        return json_response(
            StatusCode::OK,
            json!({
                "success": true,
                "route": { "domain": clean_domain, "targetPort": port_num, "projectName": proj_name }
            }),
        );
    }

    if api_path == "routes" && method == Method::DELETE {
        let Ok(body) = read_json_body(req).await else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid delete route payload" }),
            );
        };
        let clean_domain = body
            .get("domain")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase());
        let proj_name = body
            .get("name")
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
            .map(str::to_string);

        if clean_domain.is_none() && proj_name.is_none() {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid delete route payload" }),
            );
        }

        let mut affected_projects = HashSet::new();
        if let Some(ref d) = clean_domain {
            if let Ok(mut rg) = state.routes.write() {
                rg.remove(d);
            }
            if let Ok(mut pg) = state.projects.write() {
                let mut to_remove = Vec::new();
                for (pname, p) in pg.iter_mut() {
                    let before = p.routes.len();
                    p.routes.retain(|r| !r.domain.eq_ignore_ascii_case(d));
                    if p.routes.len() != before {
                        affected_projects.insert(pname.clone());
                    }
                    if p.routes.is_empty() && proj_name.as_deref().is_none_or(|pn| pn == pname) {
                        to_remove.push(pname.clone());
                    }
                }
                for k in to_remove {
                    pg.remove(&k);
                }
            }
        } else if let Some(ref pn) = proj_name {
            affected_projects.insert(pn.clone());
            state.unregister_project(pn);
        }

        if let Ok(removed) = delete_custom_route_in(
            &state.config.registry_dir,
            clean_domain.as_deref(),
            proj_name.as_deref(),
        ) {
            for r in removed {
                affected_projects.insert(r.project_name);
            }
        }

        if state.config.sync_hosts_on_route_change {
            let remaining = load_custom_routes_in(&state.config.registry_dir);
            for pname in affected_projects {
                let rem_domains: Vec<String> = remaining
                    .iter()
                    .filter(|r| r.project_name.eq_ignore_ascii_case(&pname))
                    .map(|r| r.domain.clone())
                    .collect();
                if rem_domains.is_empty() {
                    let _ = clear_hosts_block(Some(&pname), true).await;
                } else {
                    let _ = sync_hosts_block(&pname, &rem_domains, true).await;
                }
            }
        }

        return json_response(
            StatusCode::OK,
            json!({ "success": true, "deleted": clean_domain.or(proj_name) }),
        );
    }

    if api_path == "projects" && method == Method::GET {
        let projects = state.get_dashboard_projects().await;
        return json_response(
            StatusCode::OK,
            json!({ "hostmagic": true, "projects": projects }),
        );
    }

    if api_path == "projects/start" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let Some(target) = body
            .get("name")
            .or_else(|| body.get("path"))
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
        else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Project name or path is required" }),
            );
        };
        return match state.start_project_by_name_or_path(target).await {
            Ok(name) => json_response(StatusCode::OK, json!({ "success": true, "project": name })),
            Err(e) => json_response(StatusCode::BAD_REQUEST, json!({ "error": e.to_string() })),
        };
    }

    if (api_path == "projects/restart" || api_path == "projects/restart-all")
        && method == Method::POST
    {
        let body = read_json_body(req).await.unwrap_or_else(|_| json!({}));
        if let Some(target) = body
            .get("name")
            .or_else(|| body.get("path"))
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
        {
            return match state.start_project_by_name_or_path(target).await {
                Ok(name) => {
                    json_response(StatusCode::OK, json!({ "success": true, "project": name }))
                }
                Err(e) => json_response(StatusCode::BAD_REQUEST, json!({ "error": e.to_string() })),
            };
        }
        let running: Vec<String> = state
            .process_managers
            .read()
            .await
            .keys()
            .cloned()
            .collect();
        for name in &running {
            let _ = state.start_project_by_name_or_path(name).await;
        }
        return json_response(
            StatusCode::OK,
            json!({ "success": true, "restarted": running }),
        );
    }

    if api_path == "projects/stop" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let Some(target) = body
            .get("name")
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
        else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Project name is required" }),
            );
        };
        let _ = state.stop_project_by_name(target).await;
        return json_response(
            StatusCode::OK,
            json!({ "success": true, "stopped": target }),
        );
    }

    if api_path == "projects/add" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let Some(raw_path) = body.get("path").and_then(|v| v.as_str()).map(str::trim) else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Directory path is required" }),
            );
        };
        let resolved =
            crate::canonicalize_clean(raw_path).unwrap_or_else(|_| PathBuf::from(raw_path));
        let cfg_path = resolved.join(".hostmagic.json");
        if !cfg_path.exists() {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": format!(".hostmagic.json not found in \"{}\"", resolved.display()) }),
            );
        }
        let Ok(raw) = fs::read_to_string(&cfg_path) else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Failed to read .hostmagic.json" }),
            );
        };
        let Ok(config) = serde_json::from_str::<HostmagicConfig>(&raw) else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid .hostmagic.json" }),
            );
        };
        let entry = register_project_in_dir(&state.config.registry_dir, &config, &resolved);
        return match entry {
            Ok(proj) => json_response(StatusCode::OK, json!({ "success": true, "project": proj })),
            Err(e) => json_response(StatusCode::BAD_REQUEST, json!({ "error": e.to_string() })),
        };
    }

    if api_path == "projects/init-folder" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let Some(p) = body.get("path").and_then(|v| v.as_str()).map(str::trim) else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Directory path is required" }),
            );
        };
        let dom = body.get("domain").and_then(|v| v.as_str());
        return match state.init_project_at_folder(Path::new(p), dom).await {
            Ok(name) => json_response(
                StatusCode::OK,
                json!({ "success": true, "project": name, "path": p }),
            ),
            Err(e) => json_response(StatusCode::BAD_REQUEST, json!({ "error": e.to_string() })),
        };
    }

    if api_path == "projects" && method == Method::DELETE {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let Some(target) = body
            .get("name")
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
        else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Project name is required" }),
            );
        };
        let _ = unregister_project_in_dir(&state.config.registry_dir, target);
        let _ = state.stop_project_by_name(target).await;
        return json_response(
            StatusCode::OK,
            json!({ "success": true, "deleted": target }),
        );
    }

    if api_path == "projects/customize" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let Some(target) = body
            .get("name")
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str())
        else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Project name is required" }),
            );
        };
        let icon = body
            .get("icon")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let color = body
            .get("color")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let autostart = body.get("autostart").and_then(|v| v.as_bool());

        let mut reg = load_registry_in(&state.config.registry_dir);
        if let Some(proj) = reg
            .projects
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(target))
        {
            if let Some(ref ic) = icon {
                proj.icon = if ic.trim().is_empty() {
                    None
                } else {
                    Some(ic.clone())
                };
            }
            if let Some(ref col) = color {
                proj.color = if col.trim().is_empty() {
                    None
                } else {
                    Some(col.clone())
                };
            }
            if let Some(auto) = autostart {
                proj.autostart = Some(auto);
            }
            let _ = save_registry_in(&state.config.registry_dir, &reg);
        }
        return json_response(StatusCode::OK, json!({ "success": true, "name": target }));
    }

    if api_path == "projects/autostart" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let target = body
            .get("name")
            .or_else(|| body.get("projectName"))
            .and_then(|v| v.as_str());
        let autostart = body.get("autostart").and_then(|v| v.as_bool());
        if let (Some(name), Some(auto)) = (target, autostart) {
            let _ = set_project_autostart_in_dir(&state.config.registry_dir, name, auto);
            return json_response(
                StatusCode::OK,
                json!({ "success": true, "name": name, "autostart": auto }),
            );
        }
        return json_response(
            StatusCode::BAD_REQUEST,
            json!({ "error": "Project name and autostart boolean required" }),
        );
    }

    if api_path == "autostart" && method == Method::GET {
        let status = get_autostart_status();
        return json_response(
            StatusCode::OK,
            json!({ "success": true, "enabled": status.enabled, "platform": status.platform, "command": status.command }),
        );
    }

    if api_path == "autostart" && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let enabled = body
            .get("enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let res = if enabled {
            enable_autostart()
        } else {
            disable_autostart()
        };
        return match res {
            Ok(()) => json_response(
                StatusCode::OK,
                json!({ "success": true, "enabled": is_autostart_enabled() }),
            ),
            Err(e) => json_response(StatusCode::BAD_REQUEST, json!({ "error": e })),
        };
    }

    if (api_path == "ides" || api_path == "projects/ides") && method == Method::GET {
        return json_response(
            StatusCode::OK,
            json!({ "success": true, "ides": supported_ides() }),
        );
    }

    if (api_path == "projects/open-ide" || api_path == "open-ide") && method == Method::POST {
        let Ok(body) = read_json_body(req).await else {
            return json_response(StatusCode::BAD_REQUEST, json!({ "error": "Invalid JSON" }));
        };
        let ide = body
            .get("ide")
            .or_else(|| body.get("editor"))
            .and_then(|v| v.as_str())
            .unwrap_or("vscode");
        let mut target_path = body
            .get("path")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if target_path.is_none() {
            let t_name = body
                .get("name")
                .or_else(|| body.get("projectName"))
                .and_then(|v| v.as_str());
            let t_dom = body.get("domain").and_then(|v| v.as_str());
            let known = get_known_projects_with(&state.config.registry_dir, None, None);
            if let Some(found) = known.into_iter().find(|p| {
                t_name.is_some_and(|n| p.name.eq_ignore_ascii_case(n))
                    || t_dom.is_some_and(|d| {
                        p.services.iter().any(|s| s.domain.eq_ignore_ascii_case(d))
                            || d.split('.')
                                .next()
                                .is_some_and(|base| p.name.eq_ignore_ascii_case(base))
                    })
            }) && !found.path.is_empty()
            {
                target_path = Some(found.path);
            }
        }

        let Some(path_str) = target_path else {
            return json_response(
                StatusCode::BAD_REQUEST,
                json!({ "success": false, "needPath": true, "error": "Project folder is not linked yet." }),
            );
        };
        let launch_res = launch_ide(ide, Path::new(&path_str));
        let status = if launch_res.success {
            StatusCode::OK
        } else {
            StatusCode::BAD_REQUEST
        };
        return json_response(status, serde_json::to_value(launch_res).unwrap());
    }

    json_response(
        StatusCode::NOT_FOUND,
        json!({ "error": "Unknown API route" }),
    )
}

trait ProxyRouteCompat {
    #[allow(non_snake_case)]
    fn targetPort_u16(&self) -> u16;
}
impl ProxyRouteCompat for ProxyRoute {
    fn targetPort_u16(&self) -> u16 {
        self.target_port
    }
}

fn normalize_http_origin(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw.trim()).ok()?;
    if parsed.scheme() != "http" {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    match parsed.port() {
        Some(80) | None => Some(format!("http://{host}")),
        Some(port) => Some(format!("http://{host}:{port}")),
    }
}

fn parse_host_header(raw_host: &str) -> Option<(String, String)> {
    let trimmed = raw_host.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| {
            c.is_whitespace() || matches!(c, '/' | '\\' | '@' | '#' | '?') || c.is_control()
        })
    {
        return None;
    }
    let parsed = Url::parse(&format!("http://{trimmed}")).ok()?;
    let hostname = parsed.host_str()?.to_ascii_lowercase();
    let normalized = match parsed.port() {
        Some(80) | None => format!("http://{hostname}"),
        Some(port) => format!("http://{hostname}:{port}"),
    };
    Some((hostname, normalized))
}

fn authorize_control_plane_request(
    state: &Arc<GatewayState>,
    peer_addr: SocketAddr,
    req: &Request<Incoming>,
) -> bool {
    // 1. Must come from a loopback TCP peer (IPv4 127.0.0.0/8, IPv6 ::1, or ::ffff:127.x.x.x)
    if !peer_addr.ip().to_canonical().is_loopback() {
        return false;
    }

    let headers = req.headers();

    // 2. Reject proxied/tunneled requests that appear as loopback via a forwarder
    for forbidden in [
        "x-forwarded-for",
        "x-real-ip",
        "forwarded",
        "cf-connecting-ip",
    ] {
        if headers.contains_key(forbidden) {
            return false;
        }
    }

    // 3. Parse and validate Host header
    let raw_host = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let Some((hostname, normalized_host_origin)) = parse_host_header(raw_host) else {
        return false;
    };

    // 4. Reject cross-site Fetch Metadata requests from browsers
    if let Some(sfs) = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
        && !sfs.is_empty()
        && !matches!(sfs.as_str(), "same-origin" | "same-site" | "none")
    {
        return false;
    }

    // 5. Validate Origin header when present
    if let Some(origin_val) = headers.get(hyper::header::ORIGIN) {
        let Ok(origin_str) = origin_val.to_str() else {
            return false;
        };
        let Some(norm_origin) = normalize_http_origin(origin_str) else {
            return false;
        };
        if norm_origin != normalized_host_origin {
            return false;
        }
    }

    // 6. Harden mutating requests against simple-CORS text/plain CSRF and foreign Referer
    let is_mutating = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if is_mutating {
        if let Some(ct_val) = headers.get(hyper::header::CONTENT_TYPE) {
            let Ok(ct_str) = ct_val.to_str() else {
                return false;
            };
            let media_type = ct_str
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if !media_type.is_empty() && media_type != "application/json" {
                return false;
            }
        }
        if let Some(ref_val) = headers.get(hyper::header::REFERER) {
            let Ok(ref_str) = ref_val.to_str() else {
                return false;
            };
            let Some(norm_ref) = normalize_http_origin(ref_str) else {
                return false;
            };
            if norm_ref != normalized_host_origin {
                return false;
            }
        }
    }

    // 7. Confirm Host is a known local Hostmagic hostname
    if matches!(
        hostname.as_str(),
        "localhost" | "127.0.0.1" | "[::1]" | "hostmagic.settings" | "settings.hostmagic"
    ) || hostname.ends_with(".test")
        || hostname.ends_with(".localhost")
    {
        return true;
    }

    if state
        .routes
        .read()
        .ok()
        .is_some_and(|r| r.contains_key(&hostname))
    {
        return true;
    }

    get_known_projects_with(&state.config.registry_dir, None, None)
        .iter()
        .any(|p| {
            p.services
                .iter()
                .any(|s| s.domain.eq_ignore_ascii_case(&hostname))
        })
}

async fn handle_gateway_request(
    state: Arc<GatewayState>,
    peer_addr: SocketAddr,
    req: Request<Incoming>,
) -> std::result::Result<Response<RespBody>, Infallible> {
    let raw_host = req
        .headers()
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let host = raw_host
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let url_str = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .to_string();
    let pathname = url_str
        .split('?')
        .next()
        .unwrap_or("/")
        .to_ascii_lowercase();

    let is_settings_host = host == HOSTMAGIC_SETTINGS_DOMAIN || host == "settings.hostmagic";

    if !host.is_empty() && host != "localhost" && host != "127.0.0.1" && !is_settings_host {
        if state
            .routes
            .read()
            .ok()
            .is_some_and(|r| r.contains_key(&host))
            && let Ok(mut g) = state.last_active_domain.write()
        {
            *g = Some(host.clone());
        }
        if (is_auth_path(&url_str) || url_str.contains("/login") || url_str.contains("/signin"))
            && let Ok(mut g) = state.last_oauth_domain.write()
        {
            *g = Some(host.clone());
        }
        if let Ok(pg) = state.projects.read() {
            for (pname, p) in pg.iter() {
                if p.routes
                    .iter()
                    .any(|r| r.domain.eq_ignore_ascii_case(&host))
                    && let Ok(mut g) = state.last_active_project.write()
                {
                    *g = Some(pname.clone());
                    break;
                }
            }
        }
    }

    let is_control_plane =
        is_settings_host || pathname == "/__hostmagic" || pathname.starts_with("/__hostmagic/");
    if is_control_plane && !authorize_control_plane_request(&state, peer_addr, &req) {
        return Ok(json_response(
            StatusCode::FORBIDDEN,
            json!({ "error": "Forbidden: local control-plane access only" }),
        ));
    }

    if is_settings_host && matches!(pathname.as_str(), "/" | "" | "/settings" | "/dashboard")
        || matches!(
            pathname.as_str(),
            "/__hostmagic" | "/__hostmagic/" | "/__hostmagic/hub" | "/__hostmagic/settings"
        )
    {
        let routes_count = state.routes.read().map(|r| r.len()).unwrap_or(0);
        return Ok(html_response(
            StatusCode::OK,
            render_gateway_status_html(state.config.port, state.config.oauth_port, routes_count),
        ));
    }

    if let Some(api_path) = url_str.strip_prefix("/__hostmagic/api/").or_else(|| {
        is_settings_host
            .then(|| url_str.strip_prefix("/api/"))
            .flatten()
    }) {
        let clean_api = api_path.split('?').next().unwrap_or("");
        return Ok(handle_api_request(state, clean_api, req).await);
    }

    if url_str.starts_with("/__hostmagic/") {
        if pathname == "/__hostmagic/status" && *req.method() == Method::GET {
            let projects: Vec<ProjectRegistration> = state
                .projects
                .read()
                .map(|g| g.values().cloned().collect())
                .unwrap_or_default();
            return Ok(json_response(
                StatusCode::OK,
                json!({
                    "hostmagic": true,
                    "version": HOSTMAGIC_VERSION,
                    "projects": projects
                }),
            ));
        }
        if pathname == "/__hostmagic/register" && *req.method() == Method::POST {
            if let Ok(body) = read_json_body(req).await
                && let Ok(reg) = serde_json::from_value::<ProjectRegistration>(body)
            {
                let name = reg.name.clone();
                state.register_project(reg);
                return Ok(json_response(
                    StatusCode::OK,
                    json!({ "success": true, "project": name }),
                ));
            }
            return Ok(json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid project payload" }),
            ));
        }
        if pathname == "/__hostmagic/unregister" && *req.method() == Method::POST {
            if let Ok(body) = read_json_body(req).await
                && let Some(name) = body.get("name").and_then(|v| v.as_str())
            {
                state.unregister_project(name);
                return Ok(json_response(
                    StatusCode::OK,
                    json!({ "success": true, "unregistered": name }),
                ));
            }
            return Ok(json_response(
                StatusCode::BAD_REQUEST,
                json!({ "error": "Invalid project payload" }),
            ));
        }
        if pathname == "/__hostmagic/focus" && *req.method() == Method::POST {
            ping_focus_app(
                &state.config.registry_dir,
                state.config.focus_app_port,
                None,
            );
            return Ok(json_response(StatusCode::OK, json!({ "success": true })));
        }
        if pathname == "/__hostmagic/select-target"
            && let Some(proj) = Url::parse(&format!("http://localhost{url_str}"))
                .ok()
                .and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "project")
                        .map(|(_, v)| v.to_string())
                })
            && state
                .projects
                .read()
                .ok()
                .is_some_and(|g| g.contains_key(&proj))
        {
            if let Ok(mut g) = state.active_localhost_target.write() {
                *g = Some(proj.clone());
            }
            return Ok(Response::builder()
                .status(StatusCode::FOUND)
                .header(
                    SET_COOKIE,
                    format!("hostmagic_target={proj}; Path=/; SameSite=Lax"),
                )
                .header(LOCATION, "/")
                .body(full_body(""))
                .unwrap());
        }
    }

    if host == "localhost" || host == "127.0.0.1" {
        let is_oauth_cb = url_str.contains("/api/auth/callback")
            || url_str.contains("/auth/callback")
            || url_str.contains("/callback")
            || (url_str.contains("code=")
                && (url_str.contains("state=") || url_str.contains("scope=")));
        if is_oauth_cb
            && let Some(target_domain) = state.resolve_target_domain(&url_str, req.headers())
        {
            return Ok(build_oauth_redirect_response(
                &state,
                req.method(),
                &url_str,
                req.headers(),
                &target_domain,
            ));
        }

        if let Some(target_port) = state.resolve_localhost_target(&url_str, req.headers()) {
            return Ok(forward_http(state, req, target_port, raw_host, host).await);
        }

        let routes_count = state.routes.read().map(|r| r.len()).unwrap_or(0);
        return Ok(html_response(
            StatusCode::OK,
            render_gateway_status_html(state.config.port, state.config.oauth_port, routes_count),
        ));
    }

    let target_port = state.routes.read().ok().and_then(|g| g.get(&host).copied());
    if let Some(tp) = target_port {
        return Ok(forward_http(state, req, tp, raw_host, host).await);
    }

    Ok(html_response(
        StatusCode::NOT_FOUND,
        render_not_found_html(&raw_host),
    ))
}

async fn handle_oauth_bridge_request(
    state: Arc<GatewayState>,
    peer_addr: SocketAddr,
    req: Request<Incoming>,
) -> std::result::Result<Response<RespBody>, Infallible> {
    let url_str = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .to_string();

    if let Some(target_domain) = state.resolve_target_domain(&url_str, req.headers()) {
        return Ok(build_oauth_redirect_response(
            &state,
            req.method(),
            &url_str,
            req.headers(),
            &target_domain,
        ));
    }

    handle_gateway_request(state, peer_addr, req).await
}

async fn bind_dual_or_loopback(port: u16) -> Result<TcpListener> {
    if let Ok(l) = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await {
        return Ok(l);
    }
    TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
        .await
        .with_context(|| format!("Failed to bind TCP port {port}"))
}

impl GatewayHandle {
    pub async fn start(
        config: GatewayConfig,
        initial_project: Option<ProjectRegistration>,
        log_store: Option<LogStore>,
    ) -> Result<Arc<Self>> {
        let mut connector = HttpConnector::new();
        connector.set_nodelay(true);
        let client = Client::builder(TokioExecutor::new()).build(connector);

        let state = Arc::new(GatewayState {
            config: config.clone(),
            routes: RwLock::new(HashMap::new()),
            projects: RwLock::new(HashMap::new()),
            process_managers: AsyncRwLock::new(HashMap::new()),
            log_store: log_store.unwrap_or_default(),
            oauth_state_cache: Mutex::new(HashMap::new()),
            active_localhost_target: RwLock::new(None),
            last_oauth_domain: RwLock::new(None),
            last_active_domain: RwLock::new(None),
            last_active_project: RwLock::new(None),
            tunnel_env_overrides: RwLock::new(HashMap::new()),
            http_client: client,
            shutdown_notify: Notify::new(),
        });

        // Rehydrate persisted custom routes
        for cr in load_custom_routes_in(&config.registry_dir) {
            state.register_route(&cr.domain, cr.target_port);
            if let Ok(mut pg) = state.projects.write() {
                let proj =
                    pg.entry(cr.project_name.clone())
                        .or_insert_with(|| ProjectRegistration {
                            name: cr.project_name.clone(),
                            routes: Vec::new(),
                            frontend_port: None,
                            owner: Some("gateway".into()),
                            owner_pid: None,
                            path: None,
                        });
                proj.routes.push(ProxyRoute {
                    domain: cr.domain,
                    target_port: cr.target_port,
                    service_name: Some(cr.service_name),
                    service_type: Some(cr.service_type),
                });
            }
        }

        if let Some(init_proj) = initial_project {
            state.register_project(init_proj);
        }

        let main_listener = bind_dual_or_loopback(config.port).await?;
        let oauth_listener = if config.oauth_port != 0 && config.oauth_port != config.port {
            TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], config.oauth_port)))
                .await
                .ok()
        } else {
            None
        };

        let proxy_state = state.clone();
        let proxy_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = proxy_state.shutdown_notify.notified() => break,
                    accept_res = main_listener.accept() => {
                        let Ok((stream, peer_addr)) = accept_res else { break; };
                        let st = proxy_state.clone();
                        tokio::spawn(async move {
                            let io = TokioIo::new(stream);
                            let _ = http1::Builder::new()
                                .serve_connection(
                                    io,
                                    service_fn(move |req| handle_gateway_request(st.clone(), peer_addr, req)),
                                )
                                .with_upgrades()
                                .await;
                        });
                    }
                }
            }
        });

        let oauth_task = oauth_listener.map(|listener| {
            let oauth_state = state.clone();
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = oauth_state.shutdown_notify.notified() => break,
                        accept_res = listener.accept() => {
                            let Ok((stream, peer_addr)) = accept_res else { break; };
                            let st = oauth_state.clone();
                            tokio::spawn(async move {
                                let io = TokioIo::new(stream);
                                let _ = http1::Builder::new()
                                    .serve_connection(
                                        io,
                                        service_fn(move |req| handle_oauth_bridge_request(st.clone(), peer_addr, req)),
                                    )
                                    .await;
                            });
                        }
                    }
                }
            })
        });

        Ok(Arc::new(Self {
            state,
            proxy_task: Mutex::new(Some(proxy_task)),
            oauth_task: Mutex::new(oauth_task),
        }))
    }

    pub fn port(&self) -> u16 {
        self.state.config.port
    }

    pub fn oauth_port(&self) -> u16 {
        self.state.config.oauth_port
    }

    pub fn log_store(&self) -> LogStore {
        self.state.log_store.clone()
    }

    pub async fn register_project(&self, project: ProjectRegistration) {
        self.state.register_project(project);
    }

    pub async fn unregister_project(&self, project_name: &str) {
        self.state.unregister_project(project_name);
    }

    pub async fn register_route(&self, domain: &str, target_port: u16) {
        self.state.register_route(domain, target_port);
    }

    pub async fn get_dashboard_projects(&self) -> Vec<DashboardProjectInfo> {
        self.state.get_dashboard_projects().await
    }

    pub async fn get_dashboard_projects_with(
        &self,
        hosts_path: Option<&Path>,
        cwd: Option<&Path>,
    ) -> Vec<DashboardProjectInfo> {
        self.state
            .get_dashboard_projects_with(hosts_path, cwd)
            .await
    }

    pub fn set_project_tunnel_env(
        &self,
        project_name: &str,
        env_overrides: Option<HashMap<String, String>>,
    ) {
        let key = project_name.trim().to_ascii_lowercase();
        if let Ok(mut guard) = self.state.tunnel_env_overrides.write() {
            match env_overrides {
                Some(envs) => {
                    guard.insert(key, envs);
                }
                None => {
                    guard.remove(&key);
                }
            }
        }
    }

    pub async fn start_project_by_name_or_path(&self, target: &str) -> Result<String> {
        self.state.start_project_by_name_or_path(target).await
    }

    pub async fn stop_project_by_name(&self, name: &str) -> Result<String> {
        self.state.stop_project_by_name(name).await
    }

    pub async fn auto_start_projects(&self) -> Vec<String> {
        self.state.auto_start_projects().await
    }

    pub async fn add_custom_route(&self, entry: CustomRouteEntry) -> Result<()> {
        self.state.register_route(&entry.domain, entry.target_port);
        if let Ok(mut pg) = self.state.projects.write() {
            let proj =
                pg.entry(entry.project_name.clone())
                    .or_insert_with(|| ProjectRegistration {
                        name: entry.project_name.clone(),
                        routes: Vec::new(),
                        frontend_port: None,
                        owner: Some("gateway".into()),
                        owner_pid: None,
                        path: None,
                    });
            proj.routes
                .retain(|r| !r.domain.eq_ignore_ascii_case(&entry.domain));
            proj.routes.push(ProxyRoute {
                domain: entry.domain.clone(),
                target_port: entry.target_port,
                service_name: Some(entry.service_name.clone()),
                service_type: Some(entry.service_type.clone()),
            });
        }
        upsert_custom_route_in(&self.state.config.registry_dir, entry.clone())?;
        if self.state.config.sync_hosts_on_route_change {
            let _ = sync_hosts_block(&entry.project_name, &[entry.domain], true).await;
        }
        Ok(())
    }

    pub async fn delete_custom_route(&self, domain: &str, project_name: &str) -> Result<()> {
        if let Ok(mut rg) = self.state.routes.write() {
            rg.remove(&domain.trim().to_ascii_lowercase());
        }
        if let Ok(mut pg) = self.state.projects.write()
            && let Some(p) = pg.get_mut(project_name)
        {
            p.routes.retain(|r| !r.domain.eq_ignore_ascii_case(domain));
            if p.routes.is_empty() {
                pg.remove(project_name);
            }
        }
        delete_custom_route_in(
            &self.state.config.registry_dir,
            Some(domain),
            Some(project_name),
        )?;
        if self.state.config.sync_hosts_on_route_change {
            let remaining = load_custom_routes_in(&self.state.config.registry_dir);
            let rem_domains: Vec<String> = remaining
                .iter()
                .filter(|r| r.project_name.eq_ignore_ascii_case(project_name))
                .map(|r| r.domain.clone())
                .collect();
            if rem_domains.is_empty() {
                let _ = clear_hosts_block(Some(project_name), true).await;
            } else {
                let _ = sync_hosts_block(project_name, &rem_domains, true).await;
            }
        }
        Ok(())
    }

    pub async fn stop(&self) {
        let pms: Vec<Arc<ProcessManager>> = {
            let mut guard = self.state.process_managers.write().await;
            guard.drain().map(|(_, pm)| pm).collect()
        };
        for pm in pms {
            pm.stop_all().await;
        }
        self.state.shutdown_notify.notify_waiters();
        if let Ok(mut guard) = self.proxy_task.lock()
            && let Some(handle) = guard.take()
        {
            handle.abort();
        }
        if let Ok(mut guard) = self.oauth_task.lock()
            && let Some(handle) = guard.take()
        {
            handle.abort();
        }
        let _ = remove_gateway_runtime_in(&self.state.config.registry_dir, std::process::id());
    }
}

pub fn publish_gateway_runtime(
    registry_dir: &Path,
    port: u16,
    oauth_port: u16,
    mode: &str,
    pfctl_active: bool,
) {
    let _ = write_gateway_runtime_in(
        registry_dir,
        &GatewayRuntimeInfo {
            port,
            oauth_port,
            pid: std::process::id(),
            mode: mode.to_string(),
            pfctl_active,
        },
    );
}

pub async fn is_gateway_running(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(Ok(mut stream)) = tokio::time::timeout(
        Duration::from_millis(700),
        tokio::net::TcpStream::connect(addr),
    )
    .await
    else {
        return false;
    };

    let req = format!(
        "GET /__hostmagic/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    if tokio::time::timeout(Duration::from_millis(700), stream.write_all(req.as_bytes()))
        .await
        .is_err()
    {
        return false;
    }

    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_millis(700), stream.read_to_end(&mut buf)).await;
    let raw = String::from_utf8_lossy(&buf);
    let Some((_, body)) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
    else {
        return false;
    };
    let clean_body = body.trim();
    if let Ok(v) = serde_json::from_str::<Value>(clean_body) {
        return v.get("hostmagic").and_then(|b| b.as_bool()) == Some(true);
    }
    clean_body.contains("\"hostmagic\":true") || clean_body.contains("\"hostmagic\": true")
}

pub async fn register_with_gateway(port: u16, project: &ProjectRegistration) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1800))
        .build()
    else {
        return false;
    };
    client
        .post(format!("http://127.0.0.1:{port}/__hostmagic/register"))
        .json(project)
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

pub async fn unregister_from_gateway(port: u16, project_name: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return false;
    };
    client
        .post(format!("http://127.0.0.1:{port}/__hostmagic/unregister"))
        .json(&json!({ "name": project_name }))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

pub async fn push_logs_to_gateway(port: u16, target: &str, lines: &[String]) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return false;
    };
    client
        .post(format!("http://127.0.0.1:{port}/__hostmagic/api/logs/push"))
        .json(&json!({ "target": target, "lines": lines }))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

pub async fn discover_gateway_port(explicit_port: Option<u16>) -> u16 {
    if let Some(p) = explicit_port {
        return p;
    }
    let reg_dir = crate::registry::get_registry_dir();
    if let Some(rt) = read_gateway_runtime_in(&reg_dir)
        && crate::port_killer::is_process_alive(rt.pid)
        && is_gateway_running(rt.port).await
    {
        return rt.port;
    }
    let settings = load_app_settings_in(&reg_dir);
    if settings.gateway_port != 80 && is_gateway_running(settings.gateway_port).await {
        return settings.gateway_port;
    }
    if is_gateway_running(80).await {
        return 80;
    }
    settings.gateway_port
}
