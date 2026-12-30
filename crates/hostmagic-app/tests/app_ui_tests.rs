use egui::{Color32, CornerRadius, FontId, RawInput};
use hostmagic_app::ansi::{parse_ansi_to_layout_job, strip_ansi_clean};
use hostmagic_app::app::HostmagicDesktopApp;
use hostmagic_app::backend::{AppCommand, AppSnapshot, BackendHandle, GatewayMode};
use hostmagic_app::icons::{
    ControlIcon, available_project_icons, paint_brand_logo, paint_control_icon,
};
use hostmagic_app::markdown::{
    AlertKind, Block, ColumnAlign, Inline, compute_table_column_widths, is_safe_markdown_url,
    parse_markdown, render_markdown, render_markdown_with_link_handler,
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
        notes: "### Installers & Downloads\n\n\
| Platform | Package | Format | Notes |\n\
| --- | --- | --- | --- |\n\
| **Windows (x86_64)** | `Hostmagic-1.3.0-windows-x64-setup.exe` | Inno Setup Installer | Installs Desktop App, `hostmagic` / `hm` CLI, `PATH`, and `hostmagic://` |\n\n\
### Changelog\n\n\
- **Auto-Updater:** Added SHA-256 verified updates.\n\
- **Full Changelog**: https://github.com/obeduri/hostmagic-rust/compare/v1.2.1...v1.3.0"
            .into(),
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

#[test]
fn markdown_parser_handles_gfm_release_notes_and_inline_styles() {
    let md = "\
## Hostmagic v1.4.1

Pure-Rust router with *italic*, **bold**, ~~deprecated~~, and `.test` domains.

### Installers & Downloads

| Platform | Package | Align | Notes |
| --- | :---: | ---: | --- |
| **Windows (x86_64)** | `Hostmagic-1.4.1-windows-x64-setup.exe` | Right | Installs `hostmagic` / `hm` CLI |
| **macOS** | `Hostmagic-1.4.1-macos-universal.dmg` | Center | Drag **Hostmagic** to Applications |

- **Windows:** Run installer
  - Nested bullet item
- [x] Verified SHA-256
- [ ] Optional CLI setup

1. Download package
2. Launch app

```bash
sha256sum -c SHA256SUMS.txt
```

> [!WARNING]
> Always verify checksums before running installers.

---

See [**Docs** and `API`](https://hostmagic.app/docs), [bad](javascript:alert(1)), and (https://github.com/obeduri/hostmagic-rust/compare/v1.4.0...v1.4.1).
Wiki: https://en.wikipedia.org/wiki/Rust_(programming_language)
Repo: https://github.com/my_org/my_repo/releases/tag/v1.4.1
<!-- hidden comment -->
Line one<br>Line two
![Logo](https://hostmagic.app/logo.png)
";

    let doc = parse_markdown(md);

    // Headings
    assert!(matches!(
        &doc.blocks[0],
        Block::Heading { level: 2, inlines }
            if matches!(inlines.first(), Some(Inline::Span { text, .. }) if text == "Hostmagic v1.4.1")
    ));
    assert!(matches!(
        &doc.blocks[2],
        Block::Heading { level: 3, inlines }
            if matches!(inlines.first(), Some(Inline::Span { text, .. }) if text == "Installers & Downloads")
    ));

    // Inline styles in paragraph
    let Block::Paragraph(ref intro) = doc.blocks[1] else {
        panic!("expected intro paragraph");
    };
    assert!(intro.iter().any(|i| matches!(
        i,
        Inline::Span { text, style, .. } if text == "italic" && style.italic
    )));
    assert!(intro.iter().any(|i| matches!(
        i,
        Inline::Span { text, style, .. } if text == "bold" && style.bold
    )));
    assert!(intro.iter().any(|i| matches!(
        i,
        Inline::Span { text, style, .. } if text == "deprecated" && style.strikethrough
    )));
    assert!(intro.iter().any(|i| matches!(
        i,
        Inline::Span { text, style, .. } if text == ".test" && style.code
    )));

    // GFM table with alignments, bold, and inline code
    let Block::Table(ref table) = doc.blocks[3] else {
        panic!("expected table at block 3, got {:?}", doc.blocks[3]);
    };
    assert_eq!(
        table.alignments,
        vec![
            ColumnAlign::Left,
            ColumnAlign::Center,
            ColumnAlign::Right,
            ColumnAlign::Left
        ]
    );
    assert_eq!(table.header.len(), 4);
    assert_eq!(table.rows.len(), 2);
    assert!(table.rows[0][0].iter().any(|i| matches!(
        i,
        Inline::Span { text, style, .. } if text == "Windows (x86_64)" && style.bold
    )));
    assert!(table.rows[0][1].iter().any(|i| matches!(
        i,
        Inline::Span { text, style, .. } if text == "Hostmagic-1.4.1-windows-x64-setup.exe" && style.code
    )));

    // Unordered list with nested sublist & task list items
    let Block::List { ordered, items, .. } = &doc.blocks[4] else {
        panic!("expected unordered list");
    };
    assert!(!ordered);
    assert_eq!(items.len(), 3);
    assert!(
        items[0]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::List { .. }))
    );
    assert_eq!(items[1].task, Some(true));
    assert_eq!(items[2].task, Some(false));

    // Ordered list
    assert!(matches!(
        &doc.blocks[5],
        Block::List {
            ordered: true,
            start: 1,
            items
        } if items.len() == 2
    ));

    // Fenced code block
    assert!(matches!(
        &doc.blocks[6],
        Block::CodeBlock {
            language: Some(lang),
            code
        } if lang == "bash" && code == "sha256sum -c SHA256SUMS.txt"
    ));

    // GitHub Alert blockquote
    assert!(matches!(
        &doc.blocks[7],
        Block::BlockQuote {
            alert: Some(AlertKind::Warning),
            blocks
        } if !blocks.is_empty()
    ));

    // Thematic break
    assert!(matches!(&doc.blocks[8], Block::ThematicBreak));

    // Links, unsafe scheme rejection, bare URLs, HTML <br>, comments stripped, and images
    let all_inlines: Vec<&Inline> = doc.blocks[9..]
        .iter()
        .flat_map(|b| match b {
            Block::Paragraph(v) => v.as_slice(),
            _ => &[],
        })
        .collect();

    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            text,
            style,
            link: Some(url)
        } if text == "Docs" && style.bold && url == "https://hostmagic.app/docs"
    )));
    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            text,
            style,
            link: Some(url)
        } if text == "API" && style.code && url == "https://hostmagic.app/docs"
    )));
    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            text,
            link: None,
            ..
        } if text == "bad"
    )));
    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            link: Some(url),
            ..
        } if url == "https://github.com/obeduri/hostmagic-rust/compare/v1.4.0...v1.4.1"
    )));
    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            link: Some(url),
            ..
        } if url == "https://en.wikipedia.org/wiki/Rust_(programming_language)"
    )));
    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            link: Some(url),
            ..
        } if url == "https://github.com/my_org/my_repo/releases/tag/v1.4.1"
    )));
    assert!(all_inlines.iter().any(|i| matches!(i, Inline::HardBreak)));
    assert!(all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span {
            text,
            link: Some(url),
            ..
        } if text == "[image: Logo]" && url == "https://hostmagic.app/logo.png"
    )));
    assert!(!all_inlines.iter().any(|i| matches!(
        i,
        Inline::Span { text, .. } if text.contains("hidden comment")
    )));

    // URL safety helper
    assert!(is_safe_markdown_url("https://hostmagic.app"));
    assert!(is_safe_markdown_url("http://localhost:3000"));
    assert!(is_safe_markdown_url("mailto:support@hostmagic.app"));
    assert!(!is_safe_markdown_url("javascript:alert(1)"));
    assert!(!is_safe_markdown_url("file:///C:/Windows/win.ini"));
    assert!(!is_safe_markdown_url(""));
}

#[test]
fn markdown_table_column_width_calculator_fits_or_scrolls_cleanly() {
    // Compact 2-column table expands proportionally to fill available width without h-scroll.
    let (widths, hscroll) =
        compute_table_column_widths(&[50.0, 60.0], &[80.0, 120.0], &[50.0, 60.0], 500.0, 8.0);
    assert!(!hscroll);
    assert_eq!(widths.len(), 2);
    let total: f32 = widths.iter().sum();
    assert!((total - 500.0).abs() < 1.0, "expected ~500.0, got {total}");

    // Medium table shrinks slack gracefully without h-scroll.
    let (widths, hscroll) = compute_table_column_widths(
        &[60.0, 60.0, 60.0],
        &[180.0, 180.0, 220.0],
        &[70.0, 70.0, 70.0],
        460.0,
        8.0,
    );
    assert!(!hscroll);
    let total: f32 = widths.iter().sum();
    assert!((total - 460.0).abs() < 1.0, "expected ~460.0, got {total}");

    // Wide 4-column release table with long filenames triggers horizontal scroll instead of crushing columns.
    let (widths, hscroll) = compute_table_column_widths(
        &[60.0, 60.0, 55.0, 45.0],
        &[190.0, 260.0, 160.0, 320.0],
        &[90.0, 240.0, 100.0, 110.0],
        440.0,
        8.0,
    );
    assert!(hscroll);
    assert!(widths[1] >= 240.0);
}

#[test]
fn markdown_renderer_renders_release_notes_and_handles_link_clicks() {
    let sample_notes = "\
### Installers & Downloads

| Platform | Package | Format | Notes |
| --- | --- | --- | --- |
| **Windows (x86_64)** | `Hostmagic-1.4.1-windows-x64-setup.exe` | Inno Setup Installer | Installs Desktop App, `hostmagic` / `hm` CLI |
| **macOS** | `Hostmagic-1.4.1-macos-universal.dmg` | Universal DMG | Drag **Hostmagic** to Applications |

### Quick Install Notes

- **Windows:** Run `Hostmagic-1.4.1-windows-x64-setup.exe`.
- [x] SHA-256 verified

```bash
sha256sum -c SHA256SUMS.txt
```

> [!NOTE]
> See [Hostmagic Docs](https://hostmagic.app/docs) for details.
";

    for theme in [AppTheme::Light, AppTheme::Dark] {
        let ctx = egui::Context::default();
        install_concrete_fonts(&ctx);
        apply_concrete_theme(&ctx, theme);
        let p = palette(theme);

        for width in [600.0, 340.0] {
            let mut raw = RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 600.0),
                )),
                ..RawInput::default()
            };
            // Render twice to exercise both parse and AST cache-hit paths.
            for _ in 0..2 {
                let mut output = ctx.run_ui(raw.take(), |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        render_markdown(ui, "test_release_notes", sample_notes, &p);
                    });
                });
                assert!(!output.shapes.is_empty());
                output.textures_delta.clear();
            }
        }
    }

    // Verify clicking a rendered Markdown link dispatches the exact URL via link handler.
    let ctx = egui::Context::default();
    install_concrete_fonts(&ctx);
    apply_concrete_theme(&ctx, AppTheme::Dark);
    let p = palette(AppTheme::Dark);
    let link_md = "[Open Release](https://github.com/obeduri/hostmagic-rust/releases/tag/v1.4.1)";

    let mut link_rect = egui::Rect::NOTHING;
    let mut clicked_urls: Vec<String> = Vec::new();

    // Frame 1: measure painted widget rect.
    let mut out1 = ctx.run_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 120.0),
            )),
            ..RawInput::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let before = ui.cursor().min;
                render_markdown_with_link_handler(ui, "link_click_test", link_md, &p, |u| {
                    clicked_urls.push(u.to_string());
                });
                link_rect = egui::Rect::from_min_size(before, egui::vec2(60.0, 14.0));
            });
        },
    );
    out1.textures_delta.clear();

    let click_pos = link_rect.center();

    // Frame 2: pointer down on link.
    let mut out2 = ctx.run_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 120.0),
            )),
            events: vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..RawInput::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                render_markdown_with_link_handler(ui, "link_click_test", link_md, &p, |u| {
                    clicked_urls.push(u.to_string());
                });
            });
        },
    );
    out2.textures_delta.clear();

    // Frame 3: pointer release on link triggers click callback.
    let mut out3 = ctx.run_ui(
        RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 120.0),
            )),
            events: vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..RawInput::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                render_markdown_with_link_handler(ui, "link_click_test", link_md, &p, |u| {
                    clicked_urls.push(u.to_string());
                });
            });
        },
    );
    out3.textures_delta.clear();

    assert_eq!(
        clicked_urls,
        vec!["https://github.com/obeduri/hostmagic-rust/releases/tag/v1.4.1".to_string()]
    );
}
