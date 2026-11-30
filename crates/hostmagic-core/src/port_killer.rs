use netstat2::{AddressFamilyFlags, ProtocolFlags, ProtocolSocketInfo, TcpState, get_sockets_info};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command as StdCommand;
use sysinfo::{Pid, ProcessesToUpdate, System};
#[cfg(target_os = "windows")]
use tokio::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: Option<String>,
}

pub fn get_process_name(pid: u32) -> Option<String> {
    if let Ok(mut sys) = System::new() {
        let sys_pid = Pid::from_u32(pid);
        sys.refresh_processes(ProcessesToUpdate::Some(&[sys_pid]), true);
        if let Some(p) = sys.process(sys_pid) {
            let n = p.name().to_string_lossy().trim().to_string();
            if !n.is_empty() {
                return Some(n);
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = StdCommand::new("tasklist");
        cmd.args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"]);
        crate::hide_command_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            let trimmed = txt.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with("INFO:")
                && let Some(first) = trimmed.split(',').next()
            {
                let clean = first.trim_matches('"').trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(out) = StdCommand::new("ps")
            .args(["-p", &pid.to_string(), "-o", "comm="])
            .output()
        {
            let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !txt.is_empty() {
                return Some(txt);
            }
        }
    }

    None
}

pub fn find_process_on_port(port: u16) -> Option<ProcessInfo> {
    if let Ok(sockets) = get_sockets_info(
        AddressFamilyFlags::IPV4 | AddressFamilyFlags::IPV6,
        ProtocolFlags::TCP,
    ) {
        for sock in sockets {
            if let ProtocolSocketInfo::Tcp(tcp) = sock.protocol_socket_info
                && tcp.local_port == port
                && tcp.state == TcpState::Listen
                && let Some(&pid) = sock.associated_pids.iter().find(|&&p| p > 0)
            {
                return Some(ProcessInfo {
                    pid,
                    name: get_process_name(pid),
                });
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(out) = StdCommand::new("lsof")
            .args(["-i", &format!(":{port}"), "-sTCP:LISTEN", "-t"])
            .output()
            && let Some(first_line) = String::from_utf8_lossy(&out.stdout).lines().next()
            && let Ok(pid) = first_line.trim().parse::<u32>()
            && pid > 0
        {
            return Some(ProcessInfo {
                pid,
                name: get_process_name(pid),
            });
        }
    }

    None
}

pub fn is_process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let mut exit_code: u32 = 0;
            let ok = GetExitCodeProcess(handle, &mut exit_code);
            CloseHandle(handle);
            ok != 0 && exit_code == STILL_ACTIVE as u32
        }
    }

    #[cfg(unix)]
    {
        let res = unsafe { libc::kill(pid as libc::pid_t, 0) };
        if res == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

pub async fn signal_process_gracefully(pid: u32) -> bool {
    if pid == 0 || !is_process_alive(pid) {
        return false;
    }

    #[cfg(unix)]
    {
        let res = unsafe { libc::kill(pid as libc::pid_t, libc::SIGINT) };
        if res == 0 {
            return true;
        }
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) == 0 }
    }

    #[cfg(target_os = "windows")]
    {
        // Try clean tree kill if process isn't responding to console ctrl
        terminate_process(pid).await;
        true
    }
}

pub async fn terminate_process(pid: u32) {
    if pid == 0 {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        let mut kill_cmd = Command::new("taskkill");
        kill_cmd.args(["/F", "/T", "/PID", &pid.to_string()]);
        crate::hide_tokio_command_window(&mut kill_cmd);
        let _ = kill_cmd.status().await;

        let start = tokio::time::Instant::now();
        while is_process_alive(pid) && start.elapsed().as_millis() < 1500 {
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        }

        if is_process_alive(pid) {
            let mut ps_cmd = Command::new("powershell");
            ps_cmd.args([
                "-NoProfile",
                "-Command",
                &format!("Stop-Process -Id {pid} -Force -ErrorAction SilentlyContinue"),
            ]);
            crate::hide_tokio_command_window(&mut ps_cmd);
            let _ = ps_cmd.status().await;
        }
    }

    #[cfg(unix)]
    {
        // Collect descendants via sysinfo before signaling
        let mut pids = vec![pid];
        if let Ok(sys) = System::new_all() {
            let mut idx = 0;
            while idx < pids.len() {
                let parent = Pid::from_u32(pids[idx]);
                for (child_pid, proc_info) in sys.processes() {
                    if proc_info.parent() == Some(parent) {
                        let raw = child_pid.as_u32();
                        if !pids.contains(&raw) {
                            pids.push(raw);
                        }
                    }
                }
                idx += 1;
            }
        }

        for &p in pids.iter().rev() {
            unsafe {
                libc::kill(p as libc::pid_t, libc::SIGTERM);
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        for &p in pids.iter().rev() {
            if is_process_alive(p) {
                unsafe {
                    libc::kill(p as libc::pid_t, libc::SIGKILL);
                }
            }
        }
    }
}

pub async fn check_and_clean_next_lock(service_dir: &Path, auto_confirm: bool) -> Option<u32> {
    let lock_path = service_dir.join(".next").join("dev").join("lock");
    if !lock_path.exists() {
        return None;
    }

    let Ok(raw) = fs::read_to_string(&lock_path) else {
        return None;
    };

    let pid = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v.get("pid").and_then(|p| p.as_u64()).map(|n| n as u32))
        .or_else(|| {
            raw.split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
                .and_then(|s| s.parse::<u32>().ok())
        });

    if let Some(p) = pid
        && p > 0
        && is_process_alive(p)
    {
        if auto_confirm {
            terminate_process(p).await;
            let _ = fs::remove_file(&lock_path);
        }
        return Some(p);
    }

    let _ = fs::remove_file(&lock_path);
    None
}

pub async fn free_port_if_occupied(port: u16, _service_label: &str, auto_confirm: bool) -> bool {
    let my_pid = std::process::id();
    for _attempt in 0..3 {
        let Some(proc_info) = find_process_on_port(port) else {
            return true;
        };
        if proc_info.pid == my_pid {
            return true;
        }
        if !auto_confirm {
            return false;
        }
        terminate_process(proc_info.pid).await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if find_process_on_port(port).is_none_or(|p| p.pid == my_pid) {
            return true;
        }
    }
    false
}
