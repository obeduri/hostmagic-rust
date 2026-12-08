use egui::{Color32, CornerRadius, FontId, RawInput};
use hostmagic_app::ansi::{parse_ansi_to_layout_job, strip_ansi_clean};
use hostmagic_app::app::HostmagicDesktopApp;
use hostmagic_app::backend::{AppCommand, AppSnapshot, BackendHandle, GatewayMode};
use hostmagic_app::icons::{
    ControlIcon, available_project_icons, paint_brand_logo, paint_control_icon,
};
use hostmagic_app::menubar::{MenuAction, map_menu_id, render_inapp_menubar};
use hostmagic_app::notifications::{
    NotificationKind, build_windows_toast_xml, format_notification_parts,
};
use hostmagic_app::theme::{
    apply_concrete_theme, body_font, concrete_visuals, display_font, display_font_family,
    install_concrete_fonts, mixed_numeric_job, palette, parse_hex_color, preset_swatches,
};
use hostmagic_app::tray::{TrayAction, map_menu_id_to_action, should_open_window_on_tray_event};
use hostmagic_core::hosts::ExternalHostEntry;
use hostmagic_core::types::{
    AppTheme, CustomRouteEntry, DashboardProjectInfo, DashboardServiceInfo, ServiceType,
};
use std::sync::Arc;
use tokio::sync::mpsc;
use tray_icon::dpi::PhysicalPosition;
use tray_icon::menu::MenuId;
use tray_icon::{MouseButton, MouseButtonState, Rect as TrayRect, TrayIconEvent, TrayIconId};

#[test]
fn concrete_signal_theme_enforces_zero_radius_and_exact_tokens() {
    let light = palette(AppTheme::Light);
    assert_eq!(light.bg, Color32::from_rgb(0xf4, 0xf3, 0xee));
    assert_eq!(light.accent, Color32::from_rgb(0xd9, 0x32, 0x00));

    let dark = palette(AppTheme::Dark);
    assert_eq!(dark.bg, Color32::from_rgb(0x00, 0x00, 0x00));
    assert_eq!(dark.surface, Color32::from_rgb(0x11, 0x11, 0x10));

    let visuals = concrete_visuals(AppTheme::Light);
    assert_eq!(visuals.window_corner_radius, CornerRadius::ZERO);
    assert_eq!(visuals.widgets.inactive.corner_radius, CornerRadius::ZERO);

    assert_eq!(
        parse_hex_color("#d93200"),
        Some(Color32::from_rgb(0xd9, 0x32, 0x00))
    );
    assert_eq!(preset_swatches().len(), 12);
    assert_eq!(available_project_icons().len(), 24);
}

#[test]
fn dark_and_light_theme_toggle_updates_context_and_backend_snapshot() {
    let ctx = egui::Context::default();
    apply_concrete_theme(&ctx, AppTheme::Dark);
    assert_eq!(ctx.theme(), egui::Theme::Dark);
    assert_eq!(
        ctx.global_style().visuals.panel_fill,
        Color32::from_rgb(0x00, 0x00, 0x00)
    );
    assert_eq!(
        ctx.global_style().visuals.window_fill,
        Color32::from_rgb(0x11, 0x11, 0x10)
    );

    apply_concrete_theme(&ctx, AppTheme::Light);
    assert_eq!(ctx.theme(), egui::Theme::Light);
    assert_eq!(
        ctx.global_style().visuals.panel_fill,
        Color32::from_rgb(0xf4, 0xf3, 0xee)
    );

    let (tx, _rx) = mpsc::unbounded_channel::<AppCommand>();
    let backend = BackendHandle::for_test(AppSnapshot::default(), tx);
    backend.set_theme_immediate(AppTheme::Dark, false);
    assert_eq!(
        backend.snapshot.read().unwrap().settings.theme,
        AppTheme::Dark
    );
    backend.set_theme_immediate(AppTheme::Light, false);
    assert_eq!(
        backend.snapshot.read().unwrap().settings.theme,
        AppTheme::Light
    );
}

#[test]
fn tray_menu_and_click_mapping_routes_all_actions() {
    let open = MenuId::new("open");
    let restart = MenuId::new("restart");
    let flush = MenuId::new("flush");
    let prefs = MenuId::new("prefs");
    let quit = MenuId::new("quit");

    assert_eq!(
        map_menu_id_to_action(&open, &open, &restart, &flush, &prefs, &quit),
        Some(TrayAction::OpenWindow)
    );
    assert_eq!(
        map_menu_id_to_action(&restart, &open, &restart, &flush, &prefs, &quit),
        Some(TrayAction::RestartRunning)
    );
    assert_eq!(
        map_menu_id_to_action(&flush, &open, &restart, &flush, &prefs, &quit),
        Some(TrayAction::FlushDnsSync)
    );
    assert_eq!(
        map_menu_id_to_action(&prefs, &open, &restart, &flush, &prefs, &quit),
        Some(TrayAction::OpenPreferences)
    );
    assert_eq!(
        map_menu_id_to_action(&quit, &open, &restart, &flush, &prefs, &quit),
        Some(TrayAction::Quit)
    );

    let dbl_left = TrayIconEvent::DoubleClick {
        id: TrayIconId::new("t"),
        rect: TrayRect::default(),
        position: PhysicalPosition::new(0.0, 0.0),
        button: MouseButton::Left,
    };
    assert!(should_open_window_on_tray_event(&dbl_left));

    let right_click = TrayIconEvent::Click {
        id: TrayIconId::new("t"),
        rect: TrayRect::default(),
        position: PhysicalPosition::new(0.0, 0.0),
        button: MouseButton::Right,
        button_state: MouseButtonState::Up,
    };
    assert!(!should_open_window_on_tray_event(&right_click));
}

#[test]
fn ansi_parser_colors_and_strips_cleanly() {
    let lines = vec![
        "\x1b[32mREADY\x1b[0m listening on :40000".to_string(),
        "\x1b[31;1mERROR\x1b[0m port busy".to_string(),
    ];
    let job = parse_ansi_to_layout_job(&lines, &FontId::monospace(12.0), Color32::WHITE);
    assert!(job.text.contains("READY listening on :40000"));
    assert!(job.text.contains("ERROR port busy"));
    assert!(!job.text.contains('\x1b'));
    assert_eq!(strip_ansi_clean(&lines[0]), "READY listening on :40000");
}

#[test]
fn headless_egui_renders_dashboard_modals_and_themes_without_panics() {
    let (tx, _rx) = mpsc::unbounded_channel::<AppCommand>();
    let snap = AppSnapshot {
        mode: GatewayMode::Primary {
            port: 80,
            oauth_port: 3000,
            pfctl_active: false,
        },
        projects: vec![
            DashboardProjectInfo {
                name: "demo".into(),
                path: "C:\\projects\\demo".into(),
                tld: Some("test".into()),
                icon: Some("globe".into()),
                color: Some("#d93200".into()),
                autostart: true,
                status: "running".into(),
                services: vec![DashboardServiceInfo {
                    name: "web".into(),
                    path: ".".into(),
                    service_type: ServiceType::Frontend,
                    domain: "demo.test".into(),
                    command: "npm run dev".into(),
                    port_env_var: None,
                    port: Some(45123),
                    custom_env: None,
                    url: "http://demo.test".into(),
                    live_port: Some(45123),
                }],
                routes: vec![],
                started_by_gateway: true,
                owner: Some("gateway".into()),
                owner_pid: Some(1234),
            },
            DashboardProjectInfo {
                name: "collapsed-long".into(),
                path: "C:\\Users\\developer\\workspaces\\very-deep-monorepo\\apps\\frontend".into(),
                tld: Some("test".into()),
                icon: Some("code".into()),
                color: None,
                autostart: false,
                status: "stopped".into(),
                services: vec![DashboardServiceInfo {
                    name: "web".into(),
                    path: ".".into(),
                    service_type: ServiceType::Frontend,
                    domain: "collapsed-long.test".into(),
                    command: "bun dev".into(),
                    port_env_var: None,
                    port: Some(45124),
                    custom_env: None,
                    url: "http://collapsed-long.test".into(),
                    live_port: None,
                }],
                routes: vec![],
                started_by_gateway: false,
                owner: None,
                owner_pid: None,
            },
            DashboardProjectInfo {
                name: "unlinked".into(),
                path: String::new(),
                tld: None,
                icon: None,
                color: None,
                autostart: false,
                status: "stopped".into(),
                services: vec![],
                routes: vec![],
                started_by_gateway: false,
                owner: None,
                owner_pid: None,
            },
        ],
        custom_routes: vec![CustomRouteEntry {
            project_name: "docs".into(),
            service_name: "docs".into(),
            domain: "docs.test".into(),
            target_port: 48000,
            service_type: "custom".into(),
            created_at: 1,
        }],
        external_hosts: vec![ExternalHostEntry {
            ip: "127.0.0.1".into(),
            domain: "external-app.test".into(),
            comment: Some("manual entry".into()),
        }],
        active_logs: vec!["\x1b[32mOK\x1b[0m server ready".into()],
        ..AppSnapshot::default()
    };

    let backend = Arc::new(BackendHandle::for_test(snap, tx));

    for theme in [AppTheme::Light, AppTheme::Dark] {
        for width in [1200.0, 760.0] {
            let mut app = HostmagicDesktopApp::new_headless_for_test(backend.clone(), theme);
            let ctx = egui::Context::default();
            let mut raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 800.0),
                )),
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(raw.take(), |ui| {
                app.open_all_modals_smoke(ui);
            });
            assert!(!output.shapes.is_empty());
            assert_eq!(
                ctx.theme(),
                match theme {
                    AppTheme::Light => egui::Theme::Light,
                    AppTheme::Dark => egui::Theme::Dark,
                }
            );
            output.textures_delta.clear();
        }
    }
}

#[test]
fn brand_logo_renders_at_64px_with_embedded_texture() {
    let ctx = egui::Context::default();
    let mut raw = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 200.0),
        )),
        ..RawInput::default()
    };
    let mut logo_rect = egui::Rect::NOTHING;
    let mut output = ctx.run_ui(raw.take(), |ui| {
        logo_rect = paint_brand_logo(ui, 64.0, Color32::RED, Color32::BLACK).rect;
    });
    assert_eq!(logo_rect.size(), egui::vec2(64.0, 64.0));
    assert!(
        output
            .textures_delta
            .set
            .iter()
            .any(|(_, deltas)| deltas.iter().any(|d| d.image.size() == [64, 64])),
        "expected embedded Hostmagic logo texture of size [64, 64]"
    );
    output.textures_delta.clear();
}

#[test]
fn os_notifications_xml_escapes_and_formats_severities() {
    assert_eq!(
        format_notification_parts(NotificationKind::Info, "  Copied http://demo.test  "),
        (None, "Copied http://demo.test".to_string())
    );
    assert_eq!(
        format_notification_parts(NotificationKind::Warn, "Port busy"),
        (Some("Warning"), "Port busy".to_string())
    );
    assert_eq!(
        format_notification_parts(NotificationKind::Error, "Failed <a&b>"),
        (Some("Error"), "Failed <a&b>".to_string())
    );

    let xml = build_windows_toast_xml(
        NotificationKind::Error,
        "Gateway <80> & \"oauth\"",
        Some("file:///C:/Users/test/.hostmagic/hostmagic-icon.png"),
    );
    assert!(xml.contains("<text>Error</text>"));
    assert!(xml.contains("Gateway &lt;80&gt; &amp; &quot;oauth&quot;"));
    assert!(xml.contains("placement=\"appLogoOverride\""));
    assert!(xml.contains("file:///C:/Users/test/.hostmagic/hostmagic-icon.png"));
}

#[test]
fn backend_handle_test_mode_records_notifications_without_os_dispatch() {
    let (tx, _rx) = mpsc::unbounded_channel::<AppCommand>();
    let backend = BackendHandle::for_test(AppSnapshot::default(), tx);
    backend.notify(NotificationKind::Success, "Started demo.");
    backend.notify(NotificationKind::Warn, "Ports must be 1..65535.");
    assert_eq!(
        backend.recorded_notifications(),
        vec![
            (NotificationKind::Success, "Started demo.".to_string()),
            (
                NotificationKind::Warn,
                "Ports must be 1..65535.".to_string()
            ),
        ]
    );
}

#[test]
fn control_icons_paint_cleanly_at_button_size() {
    let ctx = egui::Context::default();
    let mut raw = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 100.0),
        )),
        ..RawInput::default()
    };
    let mut output = ctx.run_ui(raw.take(), |ui| {
        for icon in [
            ControlIcon::Play,
            ControlIcon::Stop,
            ControlIcon::Restart,
            ControlIcon::Logs,
            ControlIcon::Ide,
            ControlIcon::LinkFolder,
            ControlIcon::Config,
            ControlIcon::Copy,
            ControlIcon::Clear,
            ControlIcon::Close,
            ControlIcon::Check,
            ControlIcon::Sun,
            ControlIcon::Moon,
        ] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
            paint_control_icon(ui.painter(), rect.shrink(6.5), icon, Color32::WHITE);
        }
    });
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();
}

#[test]
fn menubar_maps_ids_and_renders_inapp_bar_cleanly() {
    assert_eq!(
        map_menu_id(&MenuId::new("hm.menu.file.add_project")),
        Some(MenuAction::AddProject)
    );
    assert_eq!(
        map_menu_id(&MenuId::new("hm.menu.prefs.settings")),
        Some(MenuAction::OpenPreferences)
    );
    assert_eq!(
        map_menu_id(&MenuId::new("hm.menu.prefs.dark_mode")),
        Some(MenuAction::ToggleTheme)
    );
    assert_eq!(
        map_menu_id(&MenuId::new("hm.menu.projects.stop_all")),
        Some(MenuAction::StopAllRunning)
    );
    assert_eq!(
        map_menu_id(&MenuId::new("hm.menu.help.check_updates")),
        Some(MenuAction::CheckForUpdates)
    );
    assert_eq!(
        map_menu_id(&MenuId::new("hm.menu.help.about")),
        Some(MenuAction::OpenAbout)
    );
    assert_eq!(map_menu_id(&MenuId::new("unknown.id")), None);

    let snap = AppSnapshot::default();
    for theme in [AppTheme::Light, AppTheme::Dark] {
        let p = palette(theme);
        let ctx = egui::Context::default();
        let mut raw = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 200.0),
            )),
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(raw.take(), |ui| {
            let actions = render_inapp_menubar(ui, &snap, false, &p);
            assert!(actions.is_empty());
        });
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
    }
}

#[test]
fn inter_and_jersey_fonts_install_and_split_numbers_cleanly() {
    let ctx = egui::Context::default();
    install_concrete_fonts(&ctx);
    apply_concrete_theme(&ctx, AppTheme::Dark);

    assert_eq!(
        ctx.global_style()
            .text_styles
            .get(&egui::TextStyle::Heading)
            .map(|f| f.family.clone()),
        Some(display_font_family())
    );

    let job = mixed_numeric_job(
        "● CLI GATEWAY :80 · 20 domains",
        body_font(11.5),
        display_font(15.0),
        Color32::GRAY,
        Color32::WHITE,
    );
    let slices: Vec<(&str, bool)> = job
        .sections
        .iter()
        .map(|s| {
            (
                &job.text[usize::from(s.byte_range.start)..usize::from(s.byte_range.end)],
                s.format.font_id.family == display_font_family(),
            )
        })
        .collect();
    assert_eq!(
        slices,
        vec![
            ("● CLI GATEWAY ", false),
            (":80", true),
            (" · ", false),
            ("20", true),
            (" domains", false),
        ]
    );

    let mut raw = RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(600.0, 120.0),
        )),
        ..RawInput::default()
    };
    let mut output = ctx.run_ui(raw.take(), |ui| {
        ui.label(job.clone());
    });
    assert!(!output.shapes.is_empty());
    output.textures_delta.clear();
}

#[test]
fn update_ui_renders_all_update_states_without_panics() {
    use hostmagic_app::backend::UpdateState;
    use hostmagic_core::updater::{AvailableUpdate, ReleaseAssetInfo, UpdateInstallKind};

    let (tx, _rx) = mpsc::unbounded_channel::<AppCommand>();
    let avail = AvailableUpdate {
        version: "1.3.0".into(),
        tag_name: "v1.3.0".into(),
        html_url: "https://github.com/obeduri/hostmagic-rust/releases/tag/v1.3.0".into(),
        notes: "- Added automatic self-update check".into(),
        asset: ReleaseAssetInfo {
            name: "Hostmagic-1.3.0-windows-x64-setup.exe".into(),
            browser_download_url: "https://github.com/obeduri/hostmagic-rust/releases/download/v1.3.0/Hostmagic-1.3.0-windows-x64-setup.exe".into(),
            size: 12 * 1024 * 1024,
        },
        checksum_asset_url: Some("https://github.com/obeduri/hostmagic-rust/releases/download/v1.3.0/SHA256SUMS.txt".into()),
        install_kind: UpdateInstallKind::WindowsInnoSetup,
    };

    for state in [
        UpdateState::Checking,
        UpdateState::UpToDate {
            current_version: "1.2.1".into(),
        },
        UpdateState::Available(avail),
        UpdateState::Downloading {
            version: "1.3.0".into(),
            downloaded_bytes: 5 * 1024 * 1024,
            total_bytes: Some(12 * 1024 * 1024),
        },
        UpdateState::Installing {
            version: "1.3.0".into(),
        },
        UpdateState::Error("Network timeout".into()),
    ] {
        let snap = AppSnapshot {
            update_state: state,
            ..AppSnapshot::default()
        };
        let backend = Arc::new(BackendHandle::for_test(snap, tx.clone()));
        let mut app = HostmagicDesktopApp::new_headless_for_test(backend, AppTheme::Dark);
        let ctx = egui::Context::default();
        let mut raw = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 760.0),
            )),
            ..RawInput::default()
        };
        let mut output = ctx.run_ui(raw.take(), |ui| {
            app.open_all_modals_smoke(ui);
        });
        assert!(!output.shapes.is_empty());
        output.textures_delta.clear();
    }
}

#[test]
fn os_close_button_always_initiates_shutdown_and_never_hides_to_tray() {
    let (tx, mut rx) = mpsc::unbounded_channel::<AppCommand>();
    let mut snap = AppSnapshot::default();
    snap.settings.close_to_tray = true;
    let backend = Arc::new(BackendHandle::for_test(snap, tx));
    let mut app = HostmagicDesktopApp::new(Arc::clone(&backend), None, None, false);
    let ctx = egui::Context::default();

    let make_close_input = || {
        let mut raw = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 760.0),
            )),
            ..RawInput::default()
        };
        let mut info = egui::ViewportInfo::default();
        info.events.push(egui::ViewportEvent::Close);
        raw.viewports.insert(egui::ViewportId::ROOT, info);
        raw
    };

    // First [X] press initiates AppCommand::Shutdown and never hides to tray.
    let mut out1 = ctx.run_ui(make_close_input(), |ui| {
        app.sync_tray_and_wake_events(ui.ctx());
    });
    let cmds1 = &out1.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(cmds1.contains(&egui::ViewportCommand::CancelClose));
    assert!(!cmds1.contains(&egui::ViewportCommand::Visible(false)));
    assert!(matches!(rx.try_recv(), Ok(AppCommand::Shutdown)));
    out1.textures_delta.clear();

    // Repeated [X] press while shutting down still defers close cleanly without spawning duplicate shutdowns.
    let mut out2 = ctx.run_ui(make_close_input(), |ui| {
        app.sync_tray_and_wake_events(ui.ctx());
    });
    let cmds2 = &out2.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(cmds2.contains(&egui::ViewportCommand::CancelClose));
    assert!(rx.try_recv().is_err());
    out2.textures_delta.clear();

    // Once backend signals quit_ready, app emits ViewportCommand::Close and stops cancelling close.
    backend.snapshot.write().unwrap().quit_ready = true;
    let mut out3 = ctx.run_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 760.0),
            )),
            ..RawInput::default()
        },
        |ui| {
            app.sync_tray_and_wake_events(ui.ctx());
        },
    );
    let cmds3 = &out3.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(cmds3.contains(&egui::ViewportCommand::Close));
    assert!(!cmds3.contains(&egui::ViewportCommand::CancelClose));
    out3.textures_delta.clear();

    let mut out4 = ctx.run_ui(make_close_input(), |ui| {
        app.sync_tray_and_wake_events(ui.ctx());
    });
    let cmds4 = &out4.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(!cmds4.contains(&egui::ViewportCommand::CancelClose));
    out4.textures_delta.clear();
}
