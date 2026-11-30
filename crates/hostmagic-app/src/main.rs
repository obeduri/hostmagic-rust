#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use hostmagic_app::app::HostmagicDesktopApp;
use hostmagic_app::backend::start_backend;
use hostmagic_app::menubar::AppMenuBar;
use hostmagic_app::theme::{apply_concrete_theme, install_concrete_fonts};
use hostmagic_app::tray::{HostmagicTray, load_viewport_icon};
use hostmagic_core::port_killer::is_process_alive;
use hostmagic_core::registry::{load_app_settings, read_app_lock};
use std::io::Write;
use std::net::TcpStream;
use url::Url;

struct LaunchArgs {
    minimized: bool,
    open_domain: Option<String>,
}

fn parse_launch_args() -> LaunchArgs {
    let mut minimized = false;
    let mut open_domain = None;

    for arg in std::env::args().skip(1) {
        if arg == "--minimized" {
            minimized = true;
        } else if arg.starts_with("hostmagic://")
            && let Ok(parsed) = Url::parse(&arg)
            && let Some((_, dom)) = parsed.query_pairs().find(|(k, _)| k == "domain")
        {
            open_domain = Some(dom.to_string());
        }
    }

    LaunchArgs {
        minimized,
        open_domain,
    }
}

fn notify_existing_instance(domain: Option<&str>) -> bool {
    let Some(lock) = read_app_lock() else {
        return false;
    };
    if !is_process_alive(lock.pid) {
        return false;
    }
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", lock.control_port)) else {
        return false;
    };
    let payload = if let Some(d) = domain {
        format!("open-domain:{d}\n")
    } else {
        "focus\n".to_string()
    };
    stream.write_all(payload.as_bytes()).is_ok()
}

fn register_windows_url_scheme_if_needed() {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(exe) = std::env::current_exe() {
            let exe_str = exe.to_string_lossy().to_string();
            let cmd_val = format!("\"{exe_str}\" \"%1\"");
            let icon_val = format!("{exe_str},0");
            for args in [
                vec![
                    "add",
                    r"HKCU\Software\Classes\hostmagic",
                    "/ve",
                    "/d",
                    "URL:Hostmagic Protocol",
                    "/f",
                ],
                vec![
                    "add",
                    r"HKCU\Software\Classes\hostmagic",
                    "/v",
                    "URL Protocol",
                    "/d",
                    "",
                    "/f",
                ],
                vec![
                    "add",
                    r"HKCU\Software\Classes\hostmagic\DefaultIcon",
                    "/ve",
                    "/d",
                    &icon_val,
                    "/f",
                ],
                vec![
                    "add",
                    r"HKCU\Software\Classes\hostmagic\shell\open\command",
                    "/ve",
                    "/d",
                    &cmd_val,
                    "/f",
                ],
            ] {
                let _ = std::process::Command::new("reg")
                    .args(args)
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    if std::env::var_os("RUST_LOG").is_some() {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_writer(std::io::stderr)
            .try_init();
    }
    let launch = parse_launch_args();
    if notify_existing_instance(launch.open_domain.as_deref()) {
        return Ok(());
    }
    register_windows_url_scheme_if_needed();
    hostmagic_app::notifications::init_os_notification_identity();

    let settings = load_app_settings();
    let start_minimized =
        launch.minimized || (settings.start_minimized && launch.open_domain.is_none());

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let rt_handle = rt.handle().clone();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Hostmagic")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([760.0, 520.0])
        .with_visible(!start_minimized);

    if let Some(icon) = load_viewport_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let initial_theme = settings.theme;
    let res = eframe::run_native(
        "Hostmagic",
        native_options,
        Box::new(move |cc| {
            install_concrete_fonts(&cc.egui_ctx);
            apply_concrete_theme(&cc.egui_ctx, initial_theme);
            let backend =
                start_backend(&rt_handle, cc.egui_ctx.clone(), launch.open_domain.clone());
            let tray = HostmagicTray::new(cc.egui_ctx.clone()).ok();
            let menu_bar = AppMenuBar::new(cc, initial_theme).ok();
            Ok(Box::new(HostmagicDesktopApp::new(
                backend,
                tray,
                menu_bar,
                start_minimized,
            )))
        }),
    );
    drop(rt);
    res
}
