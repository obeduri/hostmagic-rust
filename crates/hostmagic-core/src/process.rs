use crate::port_killer::terminate_process;
use crate::proxy::push_logs_to_gateway;
use crate::types::{HostmagicConfig, ServiceRuntimeInfo, ServiceType};
use anyhow::{Context, Result};
use regex::Regex;
use std::collections::{HashMap, VecDeque};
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

    fn prepend_local_bin(service_dir: &Path, root_dir: &Path, existing_path: &str) -> String {
        let mut entries = Vec::new();
        let svc_bin = service_dir.join("node_modules/.bin");
        if svc_bin.exists() {
            entries.push(svc_bin.to_string_lossy().to_string());
        }
        let root_bin = root_dir.join("node_modules/.bin");
        if root_bin.exists() && root_bin != svc_bin {
            entries.push(root_bin.to_string_lossy().to_string());
        }
        if !existing_path.is_empty() {
            entries.push(existing_path.to_string());
        }
        let sep = if cfg!(windows) { ";" } else { ":" };
        entries.join(sep)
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

        let mut env_map: HashMap<String, String> = std::env::vars().collect();
        let custom_keys = info.service.custom_env.as_ref();
        for leaked in ["DATABASE_URL", "DIRECT_URL", "SHADOW_DATABASE_URL"] {
            if !custom_keys.is_some_and(|m| m.contains_key(leaked)) {
                env_map.remove(leaked);
            }
        }
        for (k, v) in &info.env {
            env_map.insert(k.clone(), v.clone());
        }
        let current_path = env_map.get("PATH").cloned().unwrap_or_default();
        env_map.insert(
            "PATH".to_string(),
            Self::prepend_local_bin(&service_dir, root_dir, &current_path),
        );

        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd.exe");
            c.args(["/C", &info.service.command]);
            #[cfg(windows)]
            {
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                c.creation_flags(CREATE_NO_WINDOW);
            }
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

#[allow(dead_code)]
fn _unused_path_ref(_p: &PathBuf) {}
