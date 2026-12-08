use crate::port_killer::terminate_process;
use crate::proxy::push_logs_to_gateway;
use crate::types::{HostmagicConfig, ServiceRuntimeInfo, ServiceType};
use anyhow::{Context, Result};
use regex::Regex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, RwLock};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::broadcast;

pub const MAX_LOG_LINES: usize = 1000;

#[derive(Debug, Clone)]
pub struct LogEvent {
    pub target: String,
    pub line: String,
}

#[derive(Debug, Clone)]
pub struct LogStore {
    buffers: Arc<RwLock<HashMap<String, VecDeque<String>>>>,
    tx: broadcast::Sender<LogEvent>,
}

impl Default for LogStore {
    fn default() -> Self {
        Self::new()
    }
}

impl LogStore {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self {
            buffers: Arc::new(RwLock::new(HashMap::new())),
            tx,
        }
    }

    pub fn append(&self, key: &str, line: &str) {
        let clean_key = key.trim().to_ascii_lowercase();
        if clean_key.is_empty() {
            return;
        }
        if let Ok(mut map) = self.buffers.write() {
            let buf = map.entry(clean_key.clone()).or_default();
            buf.push_back(line.to_string());
            while buf.len() > MAX_LOG_LINES {
                buf.pop_front();
            }
        }
        let _ = self.tx.send(LogEvent {
            target: clean_key,
            line: line.to_string(),
        });
    }

    pub fn get(&self, key: &str) -> Vec<String> {
        let clean_key = key.trim().to_ascii_lowercase();
        self.buffers
            .read()
            .ok()
            .and_then(|map| map.get(&clean_key).map(|q| q.iter().cloned().collect()))
            .unwrap_or_default()
    }

    pub fn clear(&self, key: Option<&str>) {
        if let Ok(mut map) = self.buffers.write() {
            match key {
                Some(k) => {
                    map.remove(&k.trim().to_ascii_lowercase());
                }
                None => map.clear(),
            }
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LogEvent> {
        self.tx.subscribe()
    }
}

pub fn strip_ansi(input: &str) -> String {
    let re =
        Regex::new(r"[\x1b\x9b][\[()#;?]*(?:[0-9]{1,4}(?:;[0-9]{0,4})*)?[0-9A-ORZcf-nqry=><~]")
            .unwrap();
    re.replace_all(input, "").into_owned()
}

pub fn build_service_runtime_infos(
    config: &HostmagicConfig,
    oauth_port: u16,
) -> Vec<ServiceRuntimeInfo> {
    build_service_runtime_infos_with_overrides(config, oauth_port, None)
}

pub fn build_service_runtime_infos_with_overrides(
    config: &HostmagicConfig,
    oauth_port: u16,
    frontend_env_overrides: Option<&HashMap<String, String>>,
) -> Vec<ServiceRuntimeInfo> {
    let frontend = config
        .services
        .iter()
        .find(|s| s.service_type == ServiceType::Frontend);
    let backend = config
        .services
        .iter()
        .find(|s| s.service_type == ServiceType::Backend);

    let frontend_url = frontend.map(|s| format!("http://{}", s.domain));
    let backend_url = backend.map(|s| format!("http://{}", s.domain));

    config
        .services
        .iter()
        .map(|service| {
            let internal_port = service.port.unwrap_or(40000);
            let clean_url = format!("http://{}", service.domain);
            let mut env = service.custom_env.clone().unwrap_or_default();
            env.insert("PORT".to_string(), internal_port.to_string());

            if let Some(ref custom_port_var) = service.port_env_var
                && custom_port_var != "PORT"
                && !custom_port_var.trim().is_empty()
            {
                env.insert(custom_port_var.clone(), internal_port.to_string());
            }

            if service.service_type == ServiceType::Frontend {
                if let Some(ref be_url) = backend_url {
                    env.insert("NEXT_PUBLIC_API_URL".into(), be_url.clone());
                    env.insert("VITE_API_URL".into(), be_url.clone());
                    env.insert("REACT_APP_API_URL".into(), be_url.clone());
                }
                env.insert("NEXT_PUBLIC_APP_URL".into(), clean_url.clone());
                env.insert("VITE_APP_URL".into(), clean_url.clone());
                env.insert("FAST_REFRESH".into(), "true".into());
                env.insert("FORCE_COLOR".into(), "1".into());
                let oauth_base = format!("http://localhost:{oauth_port}");
                env.insert("NEXTAUTH_URL".into(), oauth_base.clone());
                env.insert("AUTH_URL".into(), oauth_base);
                env.insert("AUTH_TRUST_HOST".into(), "true".into());
                if let Some(overrides) = frontend_env_overrides {
                    for (k, v) in overrides {
                        env.insert(k.clone(), v.clone());
                    }
                }
            } else if service.service_type == ServiceType::Backend {
                env.insert("APP_URL".into(), clean_url.clone());
                if let Some(ref fe_url) = frontend_url {
                    env.insert("FRONTEND_URL".into(), fe_url.clone());
                    env.insert("CORS_ORIGIN".into(), fe_url.clone());
                }
            }

            ServiceRuntimeInfo {
                service: service.clone(),
                port: internal_port,
                url: clean_url,
                env,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct ProcessManagerOptions {
    pub quiet: bool,
    pub gateway_port: Option<u16>,
    pub log_store: Option<LogStore>,
}

struct ManagedChild {
    name: String,
    pid: Option<u32>,
    child: Arc<tokio::sync::Mutex<Child>>,
    #[cfg(target_os = "windows")]
    job_handle: Option<usize>,
}

pub struct ProcessManager {
    quiet: bool,
    gateway_port: Option<u16>,
    log_store: LogStore,
    children: Arc<Mutex<Vec<ManagedChild>>>,
    queued_gateway_logs: Arc<Mutex<Vec<(String, String)>>>,
    is_shutting_down: Arc<std::sync::atomic::AtomicBool>,
}

impl ProcessManager {
    pub fn new(options: ProcessManagerOptions) -> Self {
        let log_store = options.log_store.unwrap_or_default();
        let queued = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let shutting_down = Arc::new(std::sync::atomic::AtomicBool::new(false));

        if let Some(gw_port) = options.gateway_port {
            let q = queued.clone();
            let sd = shutting_down.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    if sd.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    let batch: Vec<(String, String)> = {
                        let Ok(mut guard) = q.lock() else {
                            continue;
                        };
                        if guard.is_empty() {
                            continue;
                        }
                        let take_n = guard.len().min(100);
                        guard.drain(..take_n).collect()
                    };
                    let mut by_target: HashMap<String, Vec<String>> = HashMap::new();
                    for (t, line) in batch {
                        by_target.entry(t).or_default().push(line);
                    }
                    for (target, lines) in by_target {
                        let _ = push_logs_to_gateway(gw_port, &target, &lines).await;
                    }
                }
            });
        }

        Self {
            quiet: options.quiet,
            gateway_port: options.gateway_port,
            log_store,
            children: Arc::new(Mutex::new(Vec::new())),
            queued_gateway_logs: queued,
            is_shutting_down: shutting_down,
        }
    }

    pub fn is_quiet(&self) -> bool {
        self.quiet
    }

    pub fn log_store(&self) -> LogStore {
        self.log_store.clone()
    }

    fn format_prefix(service_type: ServiceType, name: &str) -> String {
        match service_type {
            ServiceType::Frontend => "[FRONT]".to_string(),
            ServiceType::Backend => "[BACK] ".to_string(),
            ServiceType::Custom => {
                let short: String = name.to_ascii_uppercase().chars().take(5).collect();
                format!("[{short}]")
            }
        }
    }

    pub async fn start_service(
        &self,
        root_dir: &Path,
        info: &ServiceRuntimeInfo,
        project_name: Option<&str>,
    ) -> Result<()> {
        let service_dir = if info.service.path.trim().is_empty() || info.service.path == "." {
            root_dir.to_path_buf()
        } else {
            root_dir.join(&info.service.path)
        };

        let env_map = resolve_command_env(
            &service_dir,
            root_dir,
            &info.env,
            info.service.custom_env.as_ref(),
        );

        let mut cmd = if cfg!(windows) {
            let (ps_bin, is_pwsh7) = find_windows_powershell(Some(&env_map));
            let ps_command = format_windows_powershell_command(&info.service.command, is_pwsh7);
            let mut c = Command::new(ps_bin);
            c.args(["-NoLogo", "-NonInteractive", "-Command", &ps_command]);
            crate::hide_tokio_command_window(&mut c);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", &info.service.command]);
            #[cfg(unix)]
            unsafe {
                c.pre_exec(|| {
                    libc::setpgid(0, 0);
                    Ok(())
                });
            }
            c
        };

        cmd.current_dir(&service_dir)
            .env_clear()
            .envs(env_map)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "Failed to spawn `{}` in {}",
                info.service.command,
                service_dir.display()
            )
        })?;
        let pid = child.id();

        #[cfg(target_os = "windows")]
        let job_handle = pid.and_then(assign_to_kill_on_close_job);

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child_arc = Arc::new(tokio::sync::Mutex::new(child));

        let prefix = Self::format_prefix(info.service.service_type, &info.service.name);
        let svc_name = info.service.name.clone();
        let domain = info.service.domain.clone();
        let proj_name = project_name.map(str::to_string);

        if let Some(out) = stdout {
            self.spawn_log_reader(
                out,
                prefix.clone(),
                svc_name.clone(),
                domain.clone(),
                proj_name.clone(),
            );
        }
        if let Some(err) = stderr {
            self.spawn_log_reader(
                err,
                prefix.clone(),
                svc_name.clone(),
                domain.clone(),
                proj_name.clone(),
            );
        }

        if let Ok(mut list) = self.children.lock() {
            list.push(ManagedChild {
                name: info.service.name.clone(),
                pid,
                child: child_arc,
                #[cfg(target_os = "windows")]
                job_handle,
            });
        }

        Ok(())
    }

    fn spawn_log_reader<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
        &self,
        stream: R,
        prefix: String,
        service_name: String,
        domain: String,
        project_name: Option<String>,
    ) {
        let quiet = self.quiet;
        let log_store = self.log_store.clone();
        let queued = self.queued_gateway_logs.clone();
        let has_gw = self.gateway_port.is_some();

        tokio::spawn(async move {
            let mut lines = BufReader::new(stream).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let clean = line.trim_end_matches(['\r', '\n']);
                if !quiet {
                    println!("{prefix} {clean}");
                }
                if let Some(ref p) = project_name {
                    log_store.append(p, clean);
                }
                log_store.append(&service_name, clean);
                log_store.append(&domain, clean);
                if has_gw && let Ok(mut q) = queued.lock() {
                    if let Some(ref p) = project_name {
                        q.push((p.clone(), clean.to_string()));
                    }
                    q.push((service_name.clone(), clean.to_string()));
                    q.push((domain.clone(), clean.to_string()));
                }
            }
        });
    }

    pub async fn stop_all(&self) {
        self.is_shutting_down
            .store(true, std::sync::atomic::Ordering::Relaxed);

        let drained: Vec<ManagedChild> = {
            let Ok(mut guard) = self.children.lock() else {
                return;
            };
            guard.drain(..).collect()
        };

        for item in drained {
            #[cfg(target_os = "windows")]
            if let Some(h) = item.job_handle {
                terminate_and_close_job(h);
            }

            #[cfg(unix)]
            if let Some(pid) = item.pid {
                unsafe {
                    libc::kill(-(pid as libc::pid_t), libc::SIGTERM);
                }
            }

            if let Some(pid) = item.pid {
                terminate_process(pid).await;
            }
            let mut guard = item.child.lock().await;
            let _ = guard.kill().await;
        }
    }

    pub async fn wait_for_any_exit(&self) -> Option<(String, Option<i32>)> {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if self
                .is_shutting_down
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                return None;
            }
            let snapshot: Vec<(String, Arc<tokio::sync::Mutex<Child>>)> = {
                let Ok(guard) = self.children.lock() else {
                    return None;
                };
                if guard.is_empty() {
                    return None;
                }
                guard
                    .iter()
                    .map(|c| (c.name.clone(), c.child.clone()))
                    .collect()
            };
            for (name, child) in snapshot {
                let mut guard = child.lock().await;
                if let Ok(Some(status)) = guard.try_wait() {
                    return Some((name, status.code()));
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn assign_to_kill_on_close_job(pid: u32) -> Option<usize> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_ALL_ACCESS};

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            CloseHandle(job);
            return None;
        }
        let proc_h = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
        if proc_h.is_null() {
            CloseHandle(job);
            return None;
        }
        let assigned = AssignProcessToJobObject(job, proc_h);
        CloseHandle(proc_h);
        if assigned == 0 {
            CloseHandle(job);
            return None;
        }
        Some(job as usize)
    }
}

#[cfg(target_os = "windows")]
fn terminate_and_close_job(raw_handle: usize) {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::TerminateJobObject;
    unsafe {
        let h = raw_handle as HANDLE;
        let _ = TerminateJobObject(h, 1);
        let _ = CloseHandle(h);
    }
}

fn get_env_ci<'a>(map: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    if cfg!(windows) {
        map.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    } else {
        map.get(key).map(String::as_str)
    }
}

fn contains_env_ci(map: &HashMap<String, String>, key: &str) -> bool {
    if cfg!(windows) {
        map.keys().any(|k| k.eq_ignore_ascii_case(key))
    } else {
        map.contains_key(key)
    }
}

fn remove_env_ci(map: &mut HashMap<String, String>, key: &str) {
    if cfg!(windows) {
        map.retain(|k, _| !k.eq_ignore_ascii_case(key));
    } else {
        map.remove(key);
    }
}

fn set_env_ci(map: &mut HashMap<String, String>, key: impl Into<String>, val: String) {
    let key_s = key.into();
    if cfg!(windows) {
        // Replace any differently-cased key (e.g. Windows "Path" vs "PATH") in place
        // so CreateProcessW never sees duplicate environment variable names.
        let preserved = map
            .keys()
            .find(|k| k.eq_ignore_ascii_case(&key_s))
            .cloned()
            .unwrap_or(key_s);
        map.retain(|k, _| !k.eq_ignore_ascii_case(&preserved));
        map.insert(preserved, val);
    } else {
        map.insert(key_s, val);
    }
}

fn normalize_path_key(raw: &str) -> String {
    let mut clean = raw.trim().trim_matches('"').trim().to_string();
    while clean.len() > 1
        && clean.ends_with(['/', '\\'])
        && !clean.ends_with(":\\")
        && !clean.ends_with(":/")
    {
        clean.pop();
    }
    if cfg!(windows) {
        clean.to_ascii_lowercase()
    } else {
        clean
    }
}

fn push_path_dir(dir: &Path, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    let raw = dir.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    let key = normalize_path_key(trimmed);
    if !key.is_empty() && seen.insert(key) {
        out.push(trimmed.to_string());
    }
}

fn push_path_entries(raw: &str, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    for dir in std::env::split_paths(&std::ffi::OsString::from(raw)) {
        push_path_dir(&dir, out, seen);
    }
}

#[cfg(target_os = "windows")]
fn expand_windows_percent_vars(raw: &str, env_map: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let var_name = &after[..end];
            if !var_name.is_empty()
                && let Some(val) = get_env_ci(env_map, var_name)
                    .map(str::to_string)
                    .or_else(|| std::env::var(var_name).ok())
            {
                out.push_str(&val);
            } else {
                out.push('%');
                out.push_str(var_name);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push('%');
            out.push_str(after);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

#[cfg(target_os = "windows")]
fn hydrate_windows_toolchain_vars(env_map: &mut HashMap<String, String>) {
    use crate::WinRegRoot;

    const SYSTEM_ENV_SUBKEY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    for var in [
        "BUN_INSTALL",
        "PNPM_HOME",
        "NVM_HOME",
        "NVM_SYMLINK",
        "VOLTA_HOME",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "FNM_DIR",
        "DENO_INSTALL",
        "GOPATH",
        "JAVA_HOME",
    ] {
        if contains_env_ci(env_map, var) {
            continue;
        }
        if let Some(raw) = crate::win_reg_read_string(WinRegRoot::CurrentUser, "Environment", var)
            .or_else(|| {
                crate::win_reg_read_string(WinRegRoot::LocalMachine, SYSTEM_ENV_SUBKEY, var)
            })
        {
            let expanded = expand_windows_percent_vars(&raw, env_map);
            if !expanded.trim().is_empty() {
                set_env_ci(env_map, var, expanded);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn append_windows_registry_paths(
    env_map: &HashMap<String, String>,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    use crate::WinRegRoot;

    for (root, subkey) in [
        (WinRegRoot::CurrentUser, "Environment"),
        (
            WinRegRoot::LocalMachine,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
    ] {
        if let Some(raw) = crate::win_reg_read_string(root, subkey, "Path") {
            let expanded = expand_windows_percent_vars(&raw, env_map);
            push_path_entries(&expanded, out, seen);
        }
    }
}

#[cfg(unix)]
fn unix_login_shell_path() -> Option<String> {
    use std::sync::OnceLock;
    static CACHED: OnceLock<Option<String>> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
            let (tx, rx) = std::sync::mpsc::channel();
            let _ = std::thread::Builder::new()
                .name("hostmagic-shell-path".to_string())
                .spawn(move || {
                    let out = std::process::Command::new(shell)
                        .args(["-lc", "printf '__HM_PATH__%s__HM_END__' \"$PATH\""])
                        .stdin(Stdio::null())
                        .stderr(Stdio::null())
                        .output()
                        .ok();
                    let _ = tx.send(out);
                });
            let output = rx
                .recv_timeout(std::time::Duration::from_millis(1500))
                .ok()??;
            if !output.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&output.stdout);
            let (_, after_start) = text.split_once("__HM_PATH__")?;
            let (path_val, _) = after_start.split_once("__HM_END__")?;
            let trimmed = path_val.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        })
        .clone()
}

fn env_path_dir(
    env_map: &HashMap<String, String>,
    key: &str,
    fallback: Option<PathBuf>,
) -> Option<PathBuf> {
    get_env_ci(env_map, key)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or(fallback)
}

fn discover_toolchain_bin_dirs(env_map: &HashMap<String, String>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let home = env_path_dir(
        env_map,
        if cfg!(windows) { "USERPROFILE" } else { "HOME" },
        dirs::home_dir(),
    );

    #[cfg(target_os = "windows")]
    {
        let local_app = env_path_dir(env_map, "LOCALAPPDATA", dirs::data_local_dir());
        let roaming_app = env_path_dir(env_map, "APPDATA", dirs::config_dir());
        let prog_files = env_path_dir(env_map, "ProgramFiles", None);

        if let Some(d) = env_path_dir(env_map, "BUN_INSTALL", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "PNPM_HOME", None) {
            candidates.push(d);
        }
        if let Some(d) = env_path_dir(env_map, "NVM_SYMLINK", None) {
            candidates.push(d);
        }
        if let Some(d) = env_path_dir(env_map, "FNM_DIR", None) {
            candidates.push(d.join("aliases").join("default"));
        }
        if let Some(d) = env_path_dir(env_map, "VOLTA_HOME", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "CARGO_HOME", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "DENO_INSTALL", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(ref h) = home {
            candidates.push(h.join(".bun").join("bin"));
            candidates.push(h.join("scoop").join("shims"));
            candidates.push(h.join(".cargo").join("bin"));
            candidates.push(h.join(".deno").join("bin"));
            candidates.push(h.join(".volta").join("bin"));
            candidates.push(h.join(".local").join("bin"));
        }
        if let Some(ref l) = local_app {
            candidates.push(l.join("pnpm"));
            candidates.push(l.join("Volta").join("bin"));
            candidates.push(l.join("fnm").join("aliases").join("default"));
            candidates.push(l.join("mise").join("shims"));
            candidates.push(l.join("Microsoft").join("WinGet").join("Links"));
        }
        if let Some(ref r) = roaming_app {
            candidates.push(r.join("npm"));
            candidates.push(r.join("fnm").join("aliases").join("default"));
        }
        if let Some(ref pf) = prog_files {
            candidates.push(pf.join("nodejs"));
        }
    }

    #[cfg(unix)]
    {
        if let Some(d) = env_path_dir(env_map, "BUN_INSTALL", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "PNPM_HOME", None) {
            candidates.push(d);
        }
        if let Some(d) = env_path_dir(env_map, "VOLTA_HOME", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "CARGO_HOME", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "DENO_INSTALL", None) {
            candidates.push(d.join("bin"));
        }
        if let Some(d) = env_path_dir(env_map, "FNM_DIR", None) {
            candidates.push(d.join("aliases").join("default").join("bin"));
        }
        let nvm_dir = env_path_dir(env_map, "NVM_DIR", home.as_ref().map(|h| h.join(".nvm")));
        if let Some(nvm) = nvm_dir {
            let versions_dir = nvm.join("versions").join("node");
            if let Ok(entries) = std::fs::read_dir(&versions_dir) {
                let mut versions: Vec<PathBuf> = entries
                    .filter_map(Result::ok)
                    .map(|e| e.path().join("bin"))
                    .filter(|p| p.is_dir())
                    .collect();
                versions.sort();
                if let Some(latest) = versions.pop() {
                    candidates.push(latest);
                }
            }
        }
        if let Some(ref h) = home {
            candidates.push(h.join(".bun").join("bin"));
            candidates.push(h.join(".local").join("share").join("pnpm"));
            candidates.push(h.join("Library").join("pnpm"));
            candidates.push(h.join(".npm-global").join("bin"));
            candidates.push(
                h.join(".local")
                    .join("share")
                    .join("fnm")
                    .join("aliases")
                    .join("default")
                    .join("bin"),
            );
            candidates.push(
                h.join("Library")
                    .join("Application Support")
                    .join("fnm")
                    .join("aliases")
                    .join("default")
                    .join("bin"),
            );
            candidates.push(h.join(".volta").join("bin"));
            candidates.push(h.join(".cargo").join("bin"));
            candidates.push(h.join(".deno").join("bin"));
            candidates.push(h.join(".local").join("share").join("mise").join("shims"));
            candidates.push(h.join(".local").join("bin"));
        }
        candidates.push(PathBuf::from("/opt/homebrew/bin"));
        candidates.push(PathBuf::from("/opt/homebrew/sbin"));
        candidates.push(PathBuf::from("/usr/local/bin"));
    }

    candidates.into_iter().filter(|p| p.is_dir()).collect()
}

/// Builds a deduplicated `PATH` string preserving local `extra_prefix_dirs` and
/// `existing_path` first, followed by Windows Registry / Unix login-shell `PATH`
/// and standard user package-manager bin directories.
pub fn build_runtime_path_with_env(
    env_map: &HashMap<String, String>,
    existing_path: Option<&str>,
    extra_prefix_dirs: &[PathBuf],
) -> String {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for dir in extra_prefix_dirs {
        if dir.is_dir() {
            push_path_dir(dir, &mut out, &mut seen);
        }
    }
    if let Some(raw) = existing_path {
        push_path_entries(raw, &mut out, &mut seen);
    }

    #[cfg(target_os = "windows")]
    append_windows_registry_paths(env_map, &mut out, &mut seen);

    #[cfg(unix)]
    if let Some(shell_path) = unix_login_shell_path() {
        push_path_entries(&shell_path, &mut out, &mut seen);
    }

    for dir in discover_toolchain_bin_dirs(env_map) {
        push_path_dir(&dir, &mut out, &mut seen);
    }

    let sep = if cfg!(windows) { ";" } else { ":" };
    out.join(sep)
}

/// Convenience wrapper over [`build_runtime_path_with_env`] using the current process env.
pub fn build_runtime_path(existing_path: Option<&str>, extra_prefix_dirs: &[PathBuf]) -> String {
    let env_map: HashMap<String, String> = std::env::vars().collect();
    build_runtime_path_with_env(&env_map, existing_path, extra_prefix_dirs)
}

/// Resolves the isolated service environment map from the host environment, service
/// overrides, hydrated toolchain variables, and deduplicated runtime `PATH`.
pub fn resolve_command_env(
    service_dir: &Path,
    root_dir: &Path,
    service_env: &HashMap<String, String>,
    custom_env: Option<&HashMap<String, String>>,
) -> HashMap<String, String> {
    let base: HashMap<String, String> = std::env::vars().collect();
    resolve_command_env_from_base(base, service_dir, root_dir, service_env, custom_env)
}

/// Core testable implementation of [`resolve_command_env`] accepting an explicit base map.
pub fn resolve_command_env_from_base(
    mut env_map: HashMap<String, String>,
    service_dir: &Path,
    root_dir: &Path,
    service_env: &HashMap<String, String>,
    custom_env: Option<&HashMap<String, String>>,
) -> HashMap<String, String> {
    for leaked in ["DATABASE_URL", "DIRECT_URL", "SHADOW_DATABASE_URL"] {
        if !custom_env.is_some_and(|m| contains_env_ci(m, leaked)) {
            remove_env_ci(&mut env_map, leaked);
        }
    }
    for (k, v) in service_env {
        set_env_ci(&mut env_map, k.clone(), v.clone());
    }

    #[cfg(target_os = "windows")]
    hydrate_windows_toolchain_vars(&mut env_map);

    let current_path = get_env_ci(&env_map, "PATH").map(str::to_string);
    let prefix_dirs = vec![
        service_dir.join("node_modules/.bin"),
        root_dir.join("node_modules/.bin"),
    ];
    let merged_path = build_runtime_path_with_env(&env_map, current_path.as_deref(), &prefix_dirs);
    set_env_ci(&mut env_map, "PATH", merged_path);

    env_map
}

/// Locates PowerShell on Windows, preferring PowerShell 7 (`pwsh.exe`) over legacy
/// Windows PowerShell (`powershell.exe`). Returns `(executable_path, is_pwsh7)`.
pub fn find_windows_powershell(env_map: Option<&HashMap<String, String>>) -> (PathBuf, bool) {
    let env_lookup = |key: &str| -> Option<String> {
        env_map
            .and_then(|m| get_env_ci(m, key).map(str::to_string))
            .or_else(|| std::env::var(key).ok())
    };

    let path_str = env_lookup("PATH")
        .unwrap_or_else(|| build_runtime_path(std::env::var("PATH").ok().as_deref(), &[]));

    let mut windows_apps_pwsh = None;
    for dir in std::env::split_paths(&std::ffi::OsString::from(&path_str)) {
        let candidate = dir.join("pwsh.exe");
        if !candidate.is_file() {
            continue;
        }
        if dir
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("windowsapps")
        {
            if windows_apps_pwsh.is_none() {
                windows_apps_pwsh = Some(candidate);
            }
        } else {
            return (candidate, true);
        }
    }

    for base in [env_lookup("ProgramFiles"), env_lookup("ProgramW6432")]
        .into_iter()
        .flatten()
    {
        for folder in ["7", "7-preview"] {
            let candidate = PathBuf::from(&base)
                .join("PowerShell")
                .join(folder)
                .join("pwsh.exe");
            if candidate.is_file() {
                return (candidate, true);
            }
        }
    }

    if let Some(profile) = env_lookup("USERPROFILE") {
        for segments in [
            ["scoop", "shims", "pwsh.exe"],
            [".dotnet", "tools", "pwsh.exe"],
        ] {
            let candidate = PathBuf::from(&profile)
                .join(segments[0])
                .join(segments[1])
                .join(segments[2]);
            if candidate.is_file() {
                return (candidate, true);
            }
        }
    }

    if let Some(candidate) = windows_apps_pwsh {
        return (candidate, true);
    }

    if let Some(local_app_data) = env_lookup("LOCALAPPDATA") {
        let candidate = PathBuf::from(local_app_data)
            .join("Microsoft")
            .join("WindowsApps")
            .join("pwsh.exe");
        if candidate.is_file() {
            return (candidate, true);
        }
    }

    if let Some(sys_root) = env_lookup("SystemRoot").or_else(|| env_lookup("windir")) {
        let legacy = PathBuf::from(sys_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if legacy.is_file() {
            return (legacy, false);
        }
    }

    (PathBuf::from("powershell.exe"), false)
}

/// Normalizes a service command string for execution in PowerShell (`pwsh.exe` or
/// `powershell.exe`), configuring UTF-8 output encoding, prefixing `&` on quoted
/// executable paths, and translating unquoted `&&` chains when targeting Windows
/// PowerShell 5.1 (which lacks native `&&` pipeline chaining).
pub fn format_windows_powershell_command(raw: &str, is_pwsh7: bool) -> String {
    let trimmed = raw.trim();
    const UTF8_PREFIX: &str = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8;";
    if trimmed.is_empty() {
        return UTF8_PREFIX.to_string();
    }

    let mut body = String::with_capacity(trimmed.len() + 32);
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut at_segment_start = true;

    while let Some(ch) = trimmed[i..].chars().next() {
        let ch_len = ch.len_utf8();

        if at_segment_start {
            if ch.is_ascii_whitespace() {
                body.push(ch);
                i += ch_len;
                continue;
            }
            if ch == '"' || ch == '\'' {
                body.push_str("& ");
            }
            at_segment_start = false;
        }

        if in_single {
            if ch == '\'' {
                if bytes.get(i + 1) == Some(&b'\'') {
                    body.push_str("''");
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            body.push(ch);
            i += ch_len;
            continue;
        }

        if in_double {
            if ch == '`'
                && i + 1 < bytes.len()
                && let Some(next) = trimmed[i + 1..].chars().next()
            {
                body.push(ch);
                body.push(next);
                i += 1 + next.len_utf8();
                continue;
            }
            if ch == '"' {
                in_double = false;
            }
            body.push(ch);
            i += ch_len;
            continue;
        }

        match ch {
            '`' if i + 1 < bytes.len() => {
                if let Some(next) = trimmed[i + 1..].chars().next() {
                    body.push(ch);
                    body.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
            }
            '\'' => in_single = true,
            '"' => in_double = true,
            '&' if bytes.get(i + 1) == Some(&b'&') => {
                let has_trailing_ws = bytes.get(i + 2).is_some_and(u8::is_ascii_whitespace);
                if is_pwsh7 {
                    body.push_str(if has_trailing_ws { "&&" } else { "&& " });
                } else {
                    body.push_str(
                        "; if (-not $? -or ($LASTEXITCODE -and $LASTEXITCODE -ne 0)) { exit 1 }; $global:LASTEXITCODE = 0;",
                    );
                    if !has_trailing_ws {
                        body.push(' ');
                    }
                }
                i += 2;
                at_segment_start = true;
                continue;
            }
            '|' if bytes.get(i + 1) == Some(&b'|') => {
                let has_trailing_ws = bytes.get(i + 2).is_some_and(u8::is_ascii_whitespace);
                body.push_str(if has_trailing_ws { "||" } else { "|| " });
                i += 2;
                at_segment_start = true;
                continue;
            }
            ';' => {
                body.push(';');
                i += 1;
                at_segment_start = true;
                continue;
            }
            _ => {}
        }

        body.push(ch);
        i += ch_len;
    }

    format!("{UTF8_PREFIX} {body}")
}
