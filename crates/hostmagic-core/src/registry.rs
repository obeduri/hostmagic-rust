use crate::hosts::{extract_hostmagic_blocks, get_hosts_path};
use crate::types::{
    AppLockInfo, AppSettings, CustomRouteEntry, GatewayRuntimeInfo, HostmagicConfig,
    RegisteredProject, ServiceConfig, ServiceType,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GlobalRegistry {
    #[serde(default)]
    pub projects: Vec<RegisteredProject>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CustomRoutesStore {
    #[serde(default)]
    pub routes: Vec<CustomRouteEntry>,
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn get_registry_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".hostmagic")
}

pub fn get_registry_file_path_in(base_dir: &Path) -> PathBuf {
    base_dir.join("projects.json")
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(value)?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, json)?;
    if fs::rename(&tmp, path).is_err() {
        // Fallback overwrite on platforms where rename over existing target needs replacement
        fs::write(path, serde_json::to_string_pretty(value)?)?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

pub fn load_registry_in(base_dir: &Path) -> GlobalRegistry {
    let path = get_registry_file_path_in(base_dir);
    let Ok(raw) = fs::read_to_string(path) else {
        return GlobalRegistry::default();
    };
    serde_json::from_str::<GlobalRegistry>(&raw).unwrap_or_default()
}

pub fn save_registry_in(base_dir: &Path, registry: &GlobalRegistry) -> Result<()> {
    let path = get_registry_file_path_in(base_dir);
    write_json_atomic(&path, registry)
}

pub fn load_registry() -> GlobalRegistry {
    load_registry_in(&get_registry_dir())
}

pub fn save_registry(registry: &GlobalRegistry) -> Result<()> {
    save_registry_in(&get_registry_dir(), registry)
}

fn canonical_path_string(p: &Path) -> String {
    crate::canonicalize_clean(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_string()
}

pub fn register_project_in_dir(
    base_dir: &Path,
    config: &HostmagicConfig,
    project_path: &Path,
) -> Result<RegisteredProject> {
    let mut registry = load_registry_in(base_dir);
    let resolved = canonical_path_string(project_path);
    let resolved_lower = resolved.to_ascii_lowercase();
    let name_lower = config.name.to_ascii_lowercase();
    let now = now_millis();

    let existing_idx = registry.projects.iter().position(|p| {
        p.name.to_ascii_lowercase() == name_lower
            || canonical_path_string(Path::new(&p.path)).to_ascii_lowercase() == resolved_lower
    });
    let existing = existing_idx.map(|i| registry.projects[i].clone());

    let entry = RegisteredProject {
        name: config.name.clone(),
        path: resolved,
        tld: Some(config.tld.clone().unwrap_or_else(|| "test".to_string())),
        services: config.services.clone(),
        icon: config
            .icon
            .clone()
            .or_else(|| existing.as_ref().and_then(|e| e.icon.clone())),
        color: config
            .color
            .clone()
            .or_else(|| existing.as_ref().and_then(|e| e.color.clone())),
        autostart: config
            .autostart
            .or_else(|| existing.as_ref().and_then(|e| e.autostart))
            .or(Some(false)),
        last_run: Some(now),
        created_at: Some(existing.as_ref().and_then(|e| e.created_at).unwrap_or(now)),
    };

    if let Some(idx) = existing_idx {
        registry.projects[idx] = entry.clone();
    } else {
        registry.projects.push(entry.clone());
    }

    save_registry_in(base_dir, &registry)?;
    Ok(entry)
}

pub fn register_project(
    config: &HostmagicConfig,
    project_path: &Path,
) -> Result<RegisteredProject> {
    register_project_in_dir(&get_registry_dir(), config, project_path)
}

pub fn unregister_project_in_dir(base_dir: &Path, project_name: &str) -> Result<bool> {
    let mut registry = load_registry_in(base_dir);
    let orig_len = registry.projects.len();
    let target = project_name.to_ascii_lowercase();
    registry
        .projects
        .retain(|p| p.name.to_ascii_lowercase() != target);
    if registry.projects.len() != orig_len {
        save_registry_in(base_dir, &registry)?;
        return Ok(true);
    }
    Ok(false)
}

pub fn unregister_project(project_name: &str) -> Result<bool> {
    unregister_project_in_dir(&get_registry_dir(), project_name)
}

pub fn set_project_autostart_in_dir(
    base_dir: &Path,
    project_name: &str,
    autostart: bool,
) -> Result<bool> {
    let mut registry = load_registry_in(base_dir);
    let target = project_name.to_ascii_lowercase();
    if let Some(proj) = registry
        .projects
        .iter_mut()
        .find(|p| p.name.to_ascii_lowercase() == target)
    {
        proj.autostart = Some(autostart);
        let proj_path = proj.path.clone();
        save_registry_in(base_dir, &registry)?;

        let config_path = Path::new(&proj_path).join(".hostmagic.json");
        if config_path.exists()
            && let Ok(raw) = fs::read_to_string(&config_path)
            && let Ok(mut conf) = serde_json::from_str::<HostmagicConfig>(&raw)
        {
            conf.autostart = Some(autostart);
            let _ = write_json_atomic(&config_path, &conf);
        }
        return Ok(true);
    }
    Ok(false)
}

pub fn update_project_appearance_in_dir(
    base_dir: &Path,
    project_name: &str,
    icon: Option<String>,
    color: Option<String>,
    autostart: Option<bool>,
) -> Result<bool> {
    let mut registry = load_registry_in(base_dir);
    let target = project_name.to_ascii_lowercase();
    let Some(proj) = registry
        .projects
        .iter_mut()
        .find(|p| p.name.to_ascii_lowercase() == target)
    else {
        return Ok(false);
    };

    if let Some(ic) = icon {
        proj.icon = if ic.trim().is_empty() { None } else { Some(ic) };
    }
    if let Some(col) = color {
        proj.color = if col.trim().is_empty() {
            None
        } else {
            Some(col)
        };
    }
    if let Some(auto) = autostart {
        proj.autostart = Some(auto);
    }
    let proj_path = proj.path.clone();
    save_registry_in(base_dir, &registry)?;

    if let Some(auto) = autostart {
        let config_path = Path::new(&proj_path).join(".hostmagic.json");
        if config_path.exists()
            && let Ok(raw) = fs::read_to_string(&config_path)
            && let Ok(mut conf) = serde_json::from_str::<HostmagicConfig>(&raw)
        {
            conf.autostart = Some(auto);
            let _ = write_json_atomic(&config_path, &conf);
        }
    }
    Ok(true)
}

pub fn update_project_appearance(
    project_name: &str,
    icon: Option<String>,
    color: Option<String>,
    autostart: Option<bool>,
) -> Result<bool> {
    update_project_appearance_in_dir(&get_registry_dir(), project_name, icon, color, autostart)
}

pub fn get_known_projects_with(
    base_dir: &Path,
    hosts_path: Option<&Path>,
    cwd: Option<&Path>,
) -> Vec<RegisteredProject> {
    let registry = load_registry_in(base_dir);
    let mut known_map: HashMap<String, RegisteredProject> = HashMap::new();

    for mut p in registry.projects {
        if !p.name.is_empty() {
            if p.autostart.is_none() {
                p.autostart = Some(false);
            }
            known_map.insert(p.name.to_ascii_lowercase(), p);
        }
    }

    // Fallback discovery from system hosts blocks (# BEGIN hostmagic:<project>)
    if let Some(h_path) = hosts_path
        && h_path.exists()
        && let Ok(content) = fs::read_to_string(h_path)
    {
        for (p_name, domains) in extract_hostmagic_blocks(&content) {
            let key = p_name.to_ascii_lowercase();
            if p_name == "system" || domains.is_empty() || known_map.contains_key(&key) {
                continue;
            }
            let mut matched_path = String::new();
            if let Some(cwd_dir) = cwd {
                let cwd_cfg = cwd_dir.join(".hostmagic.json");
                if cwd_cfg.exists()
                    && let Ok(raw) = fs::read_to_string(&cwd_cfg)
                    && let Ok(conf) = serde_json::from_str::<HostmagicConfig>(&raw)
                    && conf.name.to_ascii_lowercase() == key
                {
                    matched_path = cwd_dir.to_string_lossy().to_string();
                }
            }

            let services = domains
                .iter()
                .enumerate()
                .map(|(i, domain)| ServiceConfig {
                    name: domain
                        .split('.')
                        .next()
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("service-{}", i + 1)),
                    path: ".".to_string(),
                    service_type: if i == 0 {
                        ServiceType::Frontend
                    } else {
                        ServiceType::Custom
                    },
                    domain: domain.clone(),
                    command: "npm run dev".to_string(),
                    port_env_var: None,
                    port: None,
                    custom_env: None,
                })
                .collect();

            let tld = domains[0]
                .split('.')
                .next_back()
                .unwrap_or("test")
                .to_string();
            known_map.insert(
                key,
                RegisteredProject {
                    name: p_name,
                    path: matched_path,
                    tld: Some(tld),
                    services,
                    icon: None,
                    color: None,
                    autostart: Some(false),
                    last_run: None,
                    created_at: Some(now_millis()),
                },
            );
        }
    }

    // Refresh from .hostmagic.json when path exists on disk
    let mut final_list: Vec<RegisteredProject> = known_map
        .into_values()
        .map(|mut p| {
            if !p.path.is_empty() {
                let cfg_path = Path::new(&p.path).join(".hostmagic.json");
                if cfg_path.exists()
                    && let Ok(raw) = fs::read_to_string(&cfg_path)
                    && let Ok(conf) = serde_json::from_str::<HostmagicConfig>(&raw)
                    && conf.name.eq_ignore_ascii_case(&p.name)
                {
                    p.name = conf.name;
                    if conf.tld.is_some() {
                        p.tld = conf.tld;
                    }
                    if !conf.services.is_empty() {
                        p.services = conf.services;
                    }
                    if conf.autostart.is_some() {
                        p.autostart = conf.autostart;
                    }
                }
            }
            p
        })
        .collect();

    final_list.sort_by(|a, b| {
        let ta = a.last_run.or(a.created_at).unwrap_or(0);
        let tb = b.last_run.or(b.created_at).unwrap_or(0);
        tb.cmp(&ta)
    });
    final_list
}

pub fn get_known_projects() -> Vec<RegisteredProject> {
    let cwd = std::env::current_dir().ok();
    let hosts_path = get_hosts_path();
    get_known_projects_with(&get_registry_dir(), Some(&hosts_path), cwd.as_deref())
}

// --- Custom Routes Persistence ---

pub fn load_custom_routes_in(base_dir: &Path) -> Vec<CustomRouteEntry> {
    let path = base_dir.join("custom-routes.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<CustomRoutesStore>(&raw)
        .map(|s| s.routes)
        .unwrap_or_default()
}

pub fn load_custom_routes() -> Vec<CustomRouteEntry> {
    load_custom_routes_in(&get_registry_dir())
}

pub fn upsert_custom_route_in(base_dir: &Path, entry: CustomRouteEntry) -> Result<()> {
    let mut store = CustomRoutesStore {
        routes: load_custom_routes_in(base_dir),
    };
    let domain_lower = entry.domain.to_ascii_lowercase();
    store
        .routes
        .retain(|r| r.domain.to_ascii_lowercase() != domain_lower);
    store.routes.push(entry);
    write_json_atomic(&base_dir.join("custom-routes.json"), &store)
}

pub fn upsert_custom_route(entry: CustomRouteEntry) -> Result<()> {
    upsert_custom_route_in(&get_registry_dir(), entry)
}

pub fn delete_custom_route_in(
    base_dir: &Path,
    domain: Option<&str>,
    project_name: Option<&str>,
) -> Result<Vec<CustomRouteEntry>> {
    let mut store = CustomRoutesStore {
        routes: load_custom_routes_in(base_dir),
    };
    let mut removed = Vec::new();
    let d_lower = domain.map(|d| d.trim().to_ascii_lowercase());
    let p_lower = project_name.map(|p| p.trim().to_ascii_lowercase());

    let mut kept = Vec::with_capacity(store.routes.len());
    for item in store.routes {
        let match_domain = d_lower
            .as_ref()
            .is_some_and(|d| item.domain.to_ascii_lowercase() == *d);
        let match_proj = d_lower.is_none()
            && p_lower
                .as_ref()
                .is_some_and(|p| item.project_name.to_ascii_lowercase() == *p);
        if match_domain || match_proj {
            removed.push(item);
        } else {
            kept.push(item);
        }
    }
    store.routes = kept;
    write_json_atomic(&base_dir.join("custom-routes.json"), &store)?;
    Ok(removed)
}

pub fn delete_custom_route(
    domain: Option<&str>,
    project_name: Option<&str>,
) -> Result<Vec<CustomRouteEntry>> {
    delete_custom_route_in(&get_registry_dir(), domain, project_name)
}

// --- App Preferences ---

pub fn load_app_settings_in(base_dir: &Path) -> AppSettings {
    let path = base_dir.join("app-settings.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return AppSettings::default();
    };
    serde_json::from_str::<AppSettings>(&raw).unwrap_or_default()
}

pub fn save_app_settings_in(base_dir: &Path, settings: &AppSettings) -> Result<()> {
    write_json_atomic(&base_dir.join("app-settings.json"), settings)
}

pub fn load_app_settings() -> AppSettings {
    load_app_settings_in(&get_registry_dir())
}

pub fn save_app_settings(settings: &AppSettings) -> Result<()> {
    save_app_settings_in(&get_registry_dir(), settings)
}

// --- Gateway Runtime Discovery ---

pub fn write_gateway_runtime_in(base_dir: &Path, info: &GatewayRuntimeInfo) -> Result<()> {
    write_json_atomic(&base_dir.join("gateway.json"), info)
}

pub fn read_gateway_runtime_in(base_dir: &Path) -> Option<GatewayRuntimeInfo> {
    let raw = fs::read_to_string(base_dir.join("gateway.json")).ok()?;
    serde_json::from_str::<GatewayRuntimeInfo>(&raw).ok()
}

pub fn remove_gateway_runtime_in(base_dir: &Path, pid: u32) -> Result<()> {
    let path = base_dir.join("gateway.json");
    if let Some(existing) = read_gateway_runtime_in(base_dir)
        && existing.pid == pid
        && path.exists()
    {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn write_gateway_runtime(info: &GatewayRuntimeInfo) -> Result<()> {
    write_gateway_runtime_in(&get_registry_dir(), info)
}

pub fn read_gateway_runtime() -> Option<GatewayRuntimeInfo> {
    read_gateway_runtime_in(&get_registry_dir())
}

pub fn remove_gateway_runtime(pid: u32) -> Result<()> {
    remove_gateway_runtime_in(&get_registry_dir(), pid)
}

// --- Desktop Single-Instance Lock ---

pub fn write_app_lock_in(base_dir: &Path, info: &AppLockInfo) -> Result<()> {
    write_json_atomic(&base_dir.join("app.lock"), info)
}

pub fn read_app_lock_in(base_dir: &Path) -> Option<AppLockInfo> {
    let raw = fs::read_to_string(base_dir.join("app.lock")).ok()?;
    serde_json::from_str::<AppLockInfo>(&raw).ok()
}

pub fn remove_app_lock_in(base_dir: &Path, pid: u32) -> Result<()> {
    let path = base_dir.join("app.lock");
    if let Some(existing) = read_app_lock_in(base_dir)
        && existing.pid == pid
        && path.exists()
    {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn write_app_lock(info: &AppLockInfo) -> Result<()> {
    write_app_lock_in(&get_registry_dir(), info)
}

pub fn read_app_lock() -> Option<AppLockInfo> {
    read_app_lock_in(&get_registry_dir())
}

pub fn remove_app_lock(pid: u32) -> Result<()> {
    remove_app_lock_in(&get_registry_dir(), pid)
}
