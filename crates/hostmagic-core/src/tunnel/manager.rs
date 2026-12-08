use crate::port_killer::terminate_process;
use crate::tunnel::TunnelState;
use crate::tunnel::api_client::TunnelApiClient;
use crate::tunnel::auth::hash_project_path;
use crate::tunnel::binary::ensure_cloudflared_binary;
use anyhow::{Context, Result, anyhow};
use regex::Regex;
use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;

struct ActiveTunnel {
    slug: String,
    bearer_token: String,
    api_base_url: String,
    pid: Option<u32>,
    child: Arc<AsyncMutex<Child>>,
    heartbeat_task: JoinHandle<()>,
    stderr_task: JoinHandle<()>,
    #[cfg(target_os = "windows")]
    job_handle: Option<usize>,
}

/// Thread-safe lifecycle manager for `cloudflared` Quick Tunnels backed by the
/// HostMagic control plane (`/_hm/api/tunnels/*`).
#[derive(Clone, Default)]
pub struct TunnelManager {
    active: Arc<AsyncMutex<HashMap<String, ActiveTunnel>>>,
    pids_for_drop: Arc<StdMutex<Vec<u32>>>,
}

impl Drop for TunnelManager {
    fn drop(&mut self) {
        // Best-effort synchronous cleanup if dropped without an explicit stop_all()
        if Arc::strong_count(&self.pids_for_drop) == 1
            && let Ok(mut pids) = self.pids_for_drop.lock()
        {
            for pid in pids.drain(..) {
                #[cfg(unix)]
                unsafe {
                    let _ = libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
                }
                #[cfg(windows)]
                {
                    let mut cmd = std::process::Command::new("taskkill");
                    cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
                    crate::hide_command_window(&mut cmd);
                    let _ = cmd.output();
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartTunnelRequest<'a> {
    pub app_id: &'a str,
    pub app_name: &'a str,
    pub project_path: &'a Path,
    pub local_port: u16,
    pub desired_slug: Option<&'a str>,
    pub bearer_token: &'a str,
    pub api_base_url: &'a str,
}

impl TunnelManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn start_tunnel<F>(
        &self,
        req: StartTunnelRequest<'_>,
        on_state: F,
    ) -> Result<TunnelState>
    where
        F: Fn(TunnelState) + Send + Sync + 'static,
    {
        let StartTunnelRequest {
            app_id,
            app_name,
            project_path,
            local_port,
            desired_slug,
            bearer_token,
            api_base_url,
        } = req;
        let key = app_id.trim().to_ascii_lowercase();
        // Stop any existing tunnel for this app cleanly before starting a new one
        let _ = self.stop_tunnel(&key).await;

        let on_state = Arc::new(on_state);
        let progress_cb = on_state.clone();
        let cloudflared_bin = ensure_cloudflared_binary(move |downloaded, total| {
            progress_cb(TunnelState::DownloadingBinary {
                downloaded_bytes: downloaded,
                total_bytes: total,
            });
        })
        .await?;

        on_state(TunnelState::Connecting);

        let target_url = format!("http://127.0.0.1:{local_port}");
        let host_header = format!("localhost:{local_port}");

        let mut cmd = Command::new(&cloudflared_bin);
        cmd.args([
            "tunnel",
            "--no-autoupdate",
            "--url",
            &target_url,
            "--http-host-header",
            &host_header,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

        crate::hide_tokio_command_window(&mut cmd);

        #[cfg(unix)]
        unsafe {
            cmd.pre_exec(|| {
                libc::setpgid(0, 0);
                Ok(())
            });
        }

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "Failed to spawn cloudflared at {}",
                cloudflared_bin.display()
            )
        })?;
        let pid = child.id();
        if let Some(p) = pid
            && let Ok(mut guard) = self.pids_for_drop.lock()
        {
            guard.push(p);
        }

        #[cfg(target_os = "windows")]
        let job_handle = pid.and_then(assign_tunnel_job_object);

        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow!("cloudflared stderr was not captured"))?;

        let (url_tx, url_rx) = tokio::sync::oneshot::channel::<String>();
        let url_re = Regex::new(r"https://[a-z0-9-]+\.trycloudflare\.com").unwrap();

        let stderr_task = tokio::spawn(async move {
            let mut tx_opt = Some(url_tx);
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(m) = url_re.find(&line)
                    && let Some(tx) = tx_opt.take()
                {
                    let _ = tx.send(m.as_str().to_string());
                }
            }
        });

        let origin_url = match tokio::time::timeout(Duration::from_secs(20), url_rx).await {
            Ok(Ok(u)) => u,
            _ => {
                stderr_task.abort();
                #[cfg(target_os = "windows")]
                if let Some(h) = job_handle {
                    terminate_tunnel_job_object(h);
                }
                if let Some(p) = pid {
                    terminate_process(p).await;
                }
                let _ = child.kill().await;
                return Err(anyhow!(
                    "Timed out waiting for cloudflared to establish a tunnel URL"
                ));
            }
        };

        let api = TunnelApiClient::new(api_base_url)?;
        let path_hash = hash_project_path(project_path);

        let start_resp = match api
            .start_tunnel(
                bearer_token,
                app_name,
                &path_hash,
                local_port,
                &origin_url,
                desired_slug,
            )
            .await
        {
            Ok(r) => r,
            Err(err) => {
                stderr_task.abort();
                #[cfg(target_os = "windows")]
                if let Some(h) = job_handle {
                    terminate_tunnel_job_object(h);
                }
                if let Some(p) = pid {
                    terminate_process(p).await;
                }
                let _ = child.kill().await;
                return Err(err);
            }
        };

        let slug = start_resp.slug.clone();
        let public_url = start_resp.public_url.clone();
        let oauth_callback_url = start_resp.oauth_callback_base.clone();
        let auth_v5_callback_url = start_resp.auth_v5_callback_base.unwrap_or_else(|| {
            format!(
                "{}/api/auth/callback",
                api_base_url.trim().trim_end_matches('/')
            )
        });

        let child_arc = Arc::new(AsyncMutex::new(child));
        let hb_slug = slug.clone();
        let hb_token = bearer_token.to_string();
        let hb_api = api.clone();
        let hb_child = child_arc.clone();
        let hb_state_cb = on_state.clone();

        let heartbeat_task = tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            interval.tick().await; // first immediate tick skipped
            loop {
                interval.tick().await;
                {
                    let mut guard = hb_child.lock().await;
                    if let Ok(Some(status)) = guard.try_wait() {
                        hb_state_cb(TunnelState::Error(format!(
                            "cloudflared exited unexpectedly (code {:?})",
                            status.code()
                        )));
                        break;
                    }
                }
                if let Err(err) = hb_api.heartbeat(&hb_token, &hb_slug).await {
                    tracing::warn!("Tunnel heartbeat failed for {}: {err:#}", hb_slug);
                }
            }
        });

        let active_entry = ActiveTunnel {
            slug: slug.clone(),
            bearer_token: bearer_token.to_string(),
            api_base_url: api_base_url.to_string(),
            pid,
            child: child_arc,
            heartbeat_task,
            stderr_task,
            #[cfg(target_os = "windows")]
            job_handle,
        };

        self.active.lock().await.insert(key, active_entry);

        let connected = TunnelState::Connected {
            slug,
            public_url,
            oauth_callback_url,
            auth_v5_callback_url,
            local_port,
        };
        on_state(connected.clone());
        Ok(connected)
    }

    pub async fn stop_tunnel(&self, app_id: &str) -> Result<bool> {
        let key = app_id.trim().to_ascii_lowercase();
        let removed = self.active.lock().await.remove(&key);
        let Some(entry) = removed else {
            return Ok(false);
        };

        self.teardown_entry(entry).await;
        Ok(true)
    }

    pub async fn stop_all(&self) {
        let entries: Vec<ActiveTunnel> = {
            let mut guard = self.active.lock().await;
            guard.drain().map(|(_, v)| v).collect()
        };
        for entry in entries {
            self.teardown_entry(entry).await;
        }
    }

    async fn teardown_entry(&self, entry: ActiveTunnel) {
        entry.heartbeat_task.abort();
        entry.stderr_task.abort();

        #[cfg(target_os = "windows")]
        if let Some(h) = entry.job_handle {
            terminate_tunnel_job_object(h);
        }

        #[cfg(unix)]
        if let Some(pid) = entry.pid {
            unsafe {
                let _ = libc::kill(-(pid as libc::pid_t), libc::SIGTERM);
            }
        }

        if let Some(pid) = entry.pid {
            terminate_process(pid).await;
            if let Ok(mut guard) = self.pids_for_drop.lock() {
                guard.retain(|&p| p != pid);
            }
        }

        {
            let mut guard = entry.child.lock().await;
            let _ = guard.kill().await;
        }

        if let Ok(api) = TunnelApiClient::new(&entry.api_base_url) {
            let _ = api.stop_tunnel(&entry.bearer_token, &entry.slug).await;
        }
    }
}

#[cfg(target_os = "windows")]
fn assign_tunnel_job_object(pid: u32) -> Option<usize> {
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
        if SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            CloseHandle(job);
            return None;
        }
        let proc_h = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
        if proc_h.is_null() {
            CloseHandle(job);
            return None;
        }
        let ok = AssignProcessToJobObject(job, proc_h);
        CloseHandle(proc_h);
        if ok == 0 {
            CloseHandle(job);
            return None;
        }
        Some(job as usize)
    }
}

#[cfg(target_os = "windows")]
fn terminate_tunnel_job_object(raw_handle: usize) {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::TerminateJobObject;
    unsafe {
        let h = raw_handle as HANDLE;
        let _ = TerminateJobObject(h, 1);
        let _ = CloseHandle(h);
    }
}
