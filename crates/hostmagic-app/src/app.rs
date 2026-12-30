use crate::ansi::{parse_ansi_to_layout_job, strip_ansi_clean};
use crate::backend::{
    AppCommand, AppSnapshot, BackendHandle, GatewayMode, UpdateState, make_custom_route_entry,
};
use crate::icons::{
    ControlIcon, available_project_icons, paint_brand_logo, paint_control_icon, paint_project_icon,
};
use crate::markdown::render_markdown;
use crate::menubar::{AppMenuBar, MenuAction, render_inapp_menubar};
use crate::notifications::NotificationKind;
use crate::theme::{
    ConcretePalette, apply_concrete_theme, body_font, concrete_visuals, display_font,
    install_concrete_fonts, mixed_numeric_job, mono_font, palette, parse_hex_color,
    preset_swatches,
};
use crate::tray::{HostmagicTray, TrayAction};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Order, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
    ViewportCommand, pos2, vec2,
};
use hostmagic_core::ide::{IdeCategory, IdeDefinition, supported_ides};
use hostmagic_core::privileges::Port80Capability;
use hostmagic_core::tunnel::TunnelState;
use hostmagic_core::types::{
    AppSettings, AppTheme, DashboardProjectInfo, DebugTunnelTarget, ServiceType,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone)]
enum ActiveModal {
    Logs {
        target: String,
        auto_scroll: bool,
    },
    Customize {
        project_name: String,
        icon: String,
        color_hex: String,
        autostart: bool,
        is_running: bool,
    },
    AddProject {
        path_input: String,
        start_now: bool,
    },
    AddRoute {
        project_name: String,
        service_name: String,
        domain: String,
        target_port: String,
        service_type: String,
    },
    OpenIde {
        project_name: String,
        project_path: String,
        search: String,
    },
    Preferences {
        gateway_port: String,
        oauth_port: String,
        start_minimized: bool,
        auto_check_updates: bool,
        debug_mode: bool,
        debug_tunnel_target: DebugTunnelTarget,
    },
    ConfirmDeleteProject {
        project_name: String,
        icon: String,
        color_hex: String,
        autostart: bool,
        is_running: bool,
    },
    About,
    Update,
    TunnelSetup {
        project_name: String,
        slug_input: String,
    },
}

pub struct HostmagicDesktopApp {
    backend: Arc<BackendHandle>,
    tray: Option<HostmagicTray>,
    menu_bar: Option<AppMenuBar>,
    applied_theme: Option<AppTheme>,
    search_query: String,
    focus_search: bool,
    expanded_projects: HashSet<String>,
    seen_running: HashSet<String>,
    show_external_hosts: bool,
    initial_expand_done: bool,
    active_modal: Option<ActiveModal>,
    force_quit: bool,
    shutting_down: bool,
    headless_mode: bool,
}

impl HostmagicDesktopApp {
    pub fn new(
        backend: Arc<BackendHandle>,
        tray: Option<HostmagicTray>,
        menu_bar: Option<AppMenuBar>,
        start_minimized: bool,
    ) -> Self {
        let _ = start_minimized;
        Self {
            backend,
            tray,
            menu_bar,
            applied_theme: None,
            search_query: String::new(),
            focus_search: false,
            expanded_projects: HashSet::new(),
            seen_running: HashSet::new(),
            show_external_hosts: false,
            initial_expand_done: false,
            active_modal: None,
            force_quit: false,
            shutting_down: false,
            headless_mode: false,
        }
    }

    pub fn new_headless_for_test(backend: Arc<BackendHandle>, theme: AppTheme) -> Self {
        if let Ok(mut g) = backend.snapshot.write() {
            g.settings.theme = theme;
        }
        Self {
            backend,
            tray: None,
            menu_bar: None,
            applied_theme: None,
            search_query: String::new(),
            focus_search: false,
            expanded_projects: HashSet::new(),
            seen_running: HashSet::new(),
            show_external_hosts: true,
            initial_expand_done: false,
            active_modal: None,
            force_quit: false,
            shutting_down: false,
            headless_mode: true,
        }
    }

    pub fn open_preferences_modal(&mut self, settings: &AppSettings) {
        self.active_modal = Some(ActiveModal::Preferences {
            gateway_port: settings.gateway_port.to_string(),
            oauth_port: settings.oauth_port.to_string(),
            start_minimized: settings.start_minimized,
            auto_check_updates: settings.auto_check_updates,
            debug_mode: settings.debug_mode,
            debug_tunnel_target: settings.debug_tunnel_target,
        });
    }

    pub fn open_all_modals_smoke(&mut self, ui: &mut egui::Ui) {
        let snap = self.snapshot_clone();
        self.ensure_theme_applied(ui.ctx(), snap.settings.theme);

        self.active_modal = Some(ActiveModal::Logs {
            target: "demo.test".into(),
            auto_scroll: true,
        });
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::Customize {
            project_name: "demo".into(),
            icon: "globe".into(),
            color_hex: "#d93200".into(),
            autostart: true,
            is_running: false,
        });
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::AddProject {
            path_input: "C:\\demo".into(),
            start_now: true,
        });
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::AddRoute {
            project_name: "custom".into(),
            service_name: "docs".into(),
            domain: "docs.test".into(),
            target_port: "45000".into(),
            service_type: "custom".into(),
        });
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::OpenIde {
            project_name: "demo".into(),
            project_path: "C:\\demo".into(),
            search: String::new(),
        });
        self.render_dashboard_ui(ui, &snap);

        self.open_preferences_modal(&snap.settings);
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::About);
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::Update);
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::TunnelSetup {
            project_name: "demo".into(),
            slug_input: "demo".into(),
        });
        self.render_dashboard_ui(ui, &snap);

        self.active_modal = Some(ActiveModal::ConfirmDeleteProject {
            project_name: "demo".into(),
            icon: "globe".into(),
            color_hex: "#d93200".into(),
            autostart: true,
            is_running: false,
        });
        self.render_dashboard_ui(ui, &snap);
    }

    fn snapshot_clone(&self) -> AppSnapshot {
        self.backend
            .snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn ensure_theme_applied(&mut self, ctx: &egui::Context, theme: AppTheme) {
        install_concrete_fonts(ctx);
        let expected = match theme {
            AppTheme::Light => egui::Theme::Light,
            AppTheme::Dark => egui::Theme::Dark,
        };
        if self.applied_theme != Some(theme) || ctx.theme() != expected {
            self.applied_theme = Some(theme);
            apply_concrete_theme(ctx, theme);
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context, snap: &AppSnapshot) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.force_quit || snap.quit_ready {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if !self.shutting_down {
            self.shutting_down = true;
            self.backend.send(AppCommand::Shutdown);
        }
        ctx.request_repaint();
    }

    pub fn sync_tray_and_wake_events(&mut self, ctx: &egui::Context) {
        let snap = self.snapshot_clone();
        self.ensure_theme_applied(ctx, snap.settings.theme);
        self.handle_close_request(ctx, &snap);

        if let Some(ref tray) = self.tray {
            let status_txt = match &snap.mode {
                GatewayMode::Starting => "Hostmagic Gateway: Starting...".to_string(),
                GatewayMode::Primary {
                    port, pfctl_active, ..
                } => {
                    if *pfctl_active {
                        format!("Hostmagic Gateway: Active (:80 -> :{port})")
                    } else {
                        format!("Hostmagic Gateway: Active (:{port})")
                    }
                }
                GatewayMode::AttachedCli { port, .. } => {
                    format!("Hostmagic Gateway: Attached to CLI (:{port})")
                }
                GatewayMode::Error(_) => "Hostmagic Gateway: Error".to_string(),
            };
            tray.update_status_label(&status_txt);

            for action in tray.poll_actions() {
                match action {
                    TrayAction::OpenWindow => {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                        ctx.request_repaint();
                    }
                    TrayAction::RestartRunning => {
                        self.backend.send(AppCommand::RestartAll);
                    }
                    TrayAction::FlushDnsSync => {
                        self.backend.send(AppCommand::FlushDnsAndSync);
                    }
                    TrayAction::OpenPreferences => {
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                        self.open_preferences_modal(&snap.settings);
                        ctx.request_repaint();
                    }
                    TrayAction::Quit => {
                        self.force_quit = true;
                        if !self.shutting_down {
                            self.shutting_down = true;
                            self.backend.send(AppCommand::Shutdown);
                        }
                        ctx.request_repaint();
                    }
                }
            }
        }

        self.sync_menu_bar_and_shortcuts(ctx, &snap);

        let mut show_req = false;
        let mut pref_req = false;
        if let Ok(mut g) = self.backend.snapshot.write() {
            if g.show_window_requested {
                g.show_window_requested = false;
                show_req = true;
            }
            if g.open_preferences_requested {
                g.open_preferences_requested = false;
                pref_req = true;
            }
            if let Some(ref hl) = g.highlighted_domain.clone()
                && let Some(matched) = g
                    .projects
                    .iter()
                    .find(|p| p.services.iter().any(|s| s.domain.eq_ignore_ascii_case(hl)))
                    .map(|p| p.name.clone())
            {
                self.expanded_projects.insert(matched);
            }
        }
        if show_req {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if pref_req {
            self.open_preferences_modal(&snap.settings);
        }

        if snap.quit_ready && !self.headless_mode {
            self.force_quit = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            ctx.request_repaint();
        }
    }

    fn toggle_theme(&mut self, ctx: &egui::Context, current_settings: &AppSettings) {
        let next_theme = match current_settings.theme {
            AppTheme::Light => AppTheme::Dark,
            AppTheme::Dark => AppTheme::Light,
        };
        self.backend
            .set_theme_immediate(next_theme, !self.headless_mode);
        apply_concrete_theme(ctx, next_theme);
        self.applied_theme = Some(next_theme);

        let mut next = current_settings.clone();
        next.theme = next_theme;
        self.backend.send(AppCommand::SaveAppSettings(next));
    }

    fn sync_menu_bar_and_shortcuts(&mut self, ctx: &egui::Context, snap: &AppSnapshot) {
        let mut actions = Vec::new();
        if let Some(ref mut menu_bar) = self.menu_bar {
            menu_bar.sync_state(snap, self.show_external_hosts);
            actions.extend(menu_bar.poll_actions());
        }
        actions.extend(self.poll_keyboard_shortcuts(ctx));
        for action in actions {
            self.execute_menu_action(ctx, snap, action);
        }
    }

    fn poll_keyboard_shortcuts(&self, ctx: &egui::Context) -> Vec<MenuAction> {
        let mut actions = Vec::new();
        ctx.input(|i| {
            let m = i.modifiers;
            if m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::O) {
                actions.push(MenuAction::AddProject);
            }
            if m.command && m.shift && !m.alt && i.key_pressed(egui::Key::R) {
                actions.push(MenuAction::AddCustomRoute);
            }
            if m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::Comma) {
                actions.push(MenuAction::OpenPreferences);
            }
            if m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::F) {
                actions.push(MenuAction::FocusSearch);
            }
            if m.command && m.shift && !m.alt && i.key_pressed(egui::Key::T) {
                actions.push(MenuAction::ToggleTheme);
            }
            if m.command && m.shift && !m.alt && i.key_pressed(egui::Key::D) {
                actions.push(MenuAction::FlushDnsSync);
            }
            if m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::Q) {
                actions.push(MenuAction::Quit);
            }
            if !m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::F5) {
                actions.push(MenuAction::Refresh);
            }
            if !m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::F9) {
                actions.push(MenuAction::RestartRunning);
            }
            #[cfg(target_os = "macos")]
            if m.command && !m.shift && !m.alt && i.key_pressed(egui::Key::R) {
                actions.push(MenuAction::Refresh);
            }
        });
        actions
    }

    fn execute_menu_action(&mut self, ctx: &egui::Context, snap: &AppSnapshot, action: MenuAction) {
        match action {
            MenuAction::AddProject => {
                self.active_modal = Some(ActiveModal::AddProject {
                    path_input: String::new(),
                    start_now: true,
                });
            }
            MenuAction::AddCustomRoute => {
                self.active_modal = Some(ActiveModal::AddRoute {
                    project_name: "custom".into(),
                    service_name: "app".into(),
                    domain: String::new(),
                    target_port: String::new(),
                    service_type: "custom".into(),
                });
            }
            MenuAction::OpenHostsFile => {
                self.backend.send(AppCommand::OpenHostsFile);
            }
            MenuAction::OpenDataFolder => {
                let _ = open::that(hostmagic_core::registry::get_registry_dir());
            }
            MenuAction::OpenPreferences => {
                self.open_preferences_modal(&snap.settings);
            }
            MenuAction::MinimizeOrHide => {
                if self.tray.is_some() {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
            }
            MenuAction::Quit => {
                self.force_quit = true;
                if !self.shutting_down {
                    self.shutting_down = true;
                    self.backend.send(AppCommand::Shutdown);
                }
                ctx.request_repaint();
            }
            MenuAction::FocusSearch => {
                self.focus_search = true;
            }
            MenuAction::ClearSearch => {
                self.search_query.clear();
            }
            MenuAction::ToggleTheme => {
                self.toggle_theme(ctx, &snap.settings);
            }
            MenuAction::ExpandAll => {
                for pr in &snap.projects {
                    self.expanded_projects.insert(pr.name.clone());
                }
            }
            MenuAction::CollapseAll => {
                self.expanded_projects.clear();
            }
            MenuAction::ToggleExternalHosts => {
                self.show_external_hosts = !self.show_external_hosts;
            }
            MenuAction::Refresh => {
                self.backend.send(AppCommand::Refresh);
            }
            MenuAction::RestartRunning => {
                self.backend.send(AppCommand::RestartAll);
            }
            MenuAction::StopAllRunning => {
                self.backend.send(AppCommand::StopAll);
            }
            MenuAction::FlushDnsSync => {
                self.backend.send(AppCommand::FlushDnsAndSync);
            }
            MenuAction::SetupPort80 => {
                self.backend.send(AppCommand::SetupPort80Privilege);
            }
            MenuAction::ToggleAutostart => {
                self.backend
                    .send(AppCommand::ToggleAutostart(!snap.autostart_enabled));
            }
            MenuAction::ToggleStartMinimized => {
                let mut next = snap.settings.clone();
                next.start_minimized = !next.start_minimized;
                self.backend.send(AppCommand::SaveAppSettings(next));
            }
            MenuAction::CheckForUpdates => {
                self.backend
                    .send(AppCommand::CheckForUpdates { manual: true });
                self.active_modal = Some(ActiveModal::Update);
            }
            MenuAction::OpenGitHub => {
                let _ = open::that("https://github.com/obeduri/hostmagic-rust");
            }
            MenuAction::OpenAbout => {
                self.active_modal = Some(ActiveModal::About);
            }
        }
        ctx.request_repaint();
    }

    fn render_dashboard_ui(&mut self, ui: &mut Ui, snap: &AppSnapshot) {
        let mut effective_theme = self.snapshot_clone().settings.theme;
        self.ensure_theme_applied(ui.ctx(), effective_theme);
        ui.ctx().set_visuals(concrete_visuals(effective_theme));

        for pr in &snap.projects {
            if pr.status == "running" && !self.seen_running.contains(&pr.name) {
                self.seen_running.insert(pr.name.clone());
                self.expanded_projects.insert(pr.name.clone());
            }
        }
        if !self.initial_expand_done && !snap.projects.is_empty() {
            self.initial_expand_done = true;
            if snap.projects.len() <= 6 && !snap.projects.iter().any(|p| p.status == "running") {
                self.expanded_projects.insert(snap.projects[0].name.clone());
            }
        }

        let p = palette(effective_theme);

        // 0. Linux/BSD in-app menu bar (Windows/macOS use native OS menu bar via muda)
        #[cfg(target_os = "linux")]
        {
            let mut menu_actions = Vec::new();
            egui::Panel::top("hm_menubar")
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(p.surface_alt)
                        .inner_margin(Margin::symmetric(12, 4)),
                )
                .show(ui, |ui| {
                    menu_actions = render_inapp_menubar(ui, snap, self.show_external_hosts, &p);
                });
            draw_horizontal_rule(ui, 1.0, p.border_rule);
            for action in menu_actions {
                self.execute_menu_action(ui.ctx(), snap, action);
            }
        }
        let _ = render_inapp_menubar;

        // 1. Fixed Masthead + Utility Toolbar
        egui::Panel::top("hm_masthead")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.surface).inner_margin(Margin::same(0)))
            .show(ui, |ui| {
                self.render_masthead(ui, snap, &p);
            });

        // 2. Privilege Advisory Strip (when port 80 needs capability setup)
        let pfctl_already = matches!(
            snap.mode,
            GatewayMode::Primary {
                pfctl_active: true,
                ..
            }
        );
        if !pfctl_already
            && let Port80Capability::NeedsSetup {
                ref reason,
                is_appimage,
            } = snap.port80_cap
        {
            egui::Panel::top("hm_privilege_banner")
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(p.warn_bg)
                        .stroke(Stroke::new(1.0, p.border_strong))
                        .inner_margin(Margin::symmetric(20, 8)),
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(reason).size(12.5).color(p.warn_ink));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !is_appimage {
                                let label = if cfg!(target_os = "macos") {
                                    "Enable Port 80 Routing"
                                } else {
                                    "Grant Port 80 Capability"
                                };
                                if primary_btn(ui, label, &p).clicked() {
                                    self.backend.send(AppCommand::SetupPort80Privilege);
                                }
                            }
                        });
                    });
                });
        }

        // 3. Full-width Architectural KPI Bar
        egui::Panel::top("hm_kpi_strip")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.surface).inner_margin(Margin::same(0)))
            .show(ui, |ui| {
                self.render_kpi_strip(ui, snap, &p);
            });

        // Re-read theme in case Dark/Light toggle button was clicked during masthead render
        effective_theme = self.snapshot_clone().settings.theme;
        let p = palette(effective_theme);

        // 4. Main Scrollable Workspace
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin::same(0)))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .fill(Color32::TRANSPARENT)
                            .inner_margin(Margin::symmetric(20, 16))
                            .show(ui, |ui| {
                                self.render_projects_section(ui, snap, &p);
                                ui.add_space(16.0);
                                self.render_custom_routes_section(ui, snap, &p);
                                if !snap.custom_routes.is_empty() && !snap.external_hosts.is_empty()
                                {
                                    ui.add_space(16.0);
                                }
                                self.render_external_hosts_section(ui, snap, &p);
                                ui.add_space(20.0);
                            });
                    });
            });

        self.render_active_modal(ui.ctx(), snap, &p);
    }

    fn render_masthead(&mut self, ui: &mut Ui, snap: &AppSnapshot, p: &ConcretePalette) {
        // Row 1: Wordmark + Gateway Status + Primary CTAs
        let saved_item_spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;

        Frame::new()
            .fill(p.surface)
            .inner_margin(Margin::symmetric(20, 8))
            .show(ui, |ui| {
                let logo_size = 64.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(14.0, 0.0);
                    paint_brand_logo(ui, logo_size, p.accent, p.border_strong);

                    let text_h_id = ui.scope_id().with("masthead_text_h");
                    let prev_text_h = ui
                        .ctx()
                        .data(|d| d.get_temp::<f32>(text_h_id))
                        .unwrap_or(44.0);
                    let top_pad = ((logo_size - prev_text_h) * 0.5).max(0.0);

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        if top_pad > 0.0 {
                            ui.add_space(top_pad);
                        }
                        let inner = ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 1.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Hostmagic")
                                        .font(display_font(29.0))
                                        .color(p.ink),
                                );
                                let (gw_label, gw_bg, gw_ink, gw_border) = match &snap.mode {
                                    GatewayMode::Primary {
                                        port, pfctl_active, ..
                                    } => {
                                        let label = if *pfctl_active {
                                            format!("● GATEWAY :80 -> :{port}")
                                        } else {
                                            format!("● GATEWAY :{port}")
                                        };
                                        (label, p.live_bg, p.live_ink, p.live_border)
                                    }
                                    GatewayMode::AttachedCli { port, .. } => (
                                        format!("● CLI GATEWAY :{port}"),
                                        p.fe_bg,
                                        p.fe_ink,
                                        p.border_strong,
                                    ),
                                    GatewayMode::Starting => (
                                        "STARTING GATEWAY".into(),
                                        p.warn_bg,
                                        p.warn_ink,
                                        p.border_strong,
                                    ),
                                    GatewayMode::Error(_) => (
                                        "GATEWAY ERROR".into(),
                                        p.danger_bg,
                                        p.danger,
                                        p.danger,
                                    ),
                                };
                                badge_chip(ui, &gw_label, gw_bg, gw_ink, gw_border);
                                let update_pill = match &snap.update_state {
                                    UpdateState::Available(u) => Some(format!("UPDATE v{}", u.version)),
                                    UpdateState::Downloading { version, .. } => {
                                        Some(format!("UPDATING v{version}..."))
                                    }
                                    _ => None,
                                };
                                if let Some(upd_label) = update_pill
                                    && ui
                                        .add(
                                            egui::Button::new(mixed_numeric_job(
                                                &upd_label,
                                                mono_font(10.5),
                                                display_font(14.5),
                                                p.warn_ink,
                                                p.warn_ink,
                                            ))
                                            .fill(p.warn_bg)
                                            .stroke(Stroke::new(1.0, p.accent))
                                            .corner_radius(CornerRadius::ZERO),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text("Click to review and install the new Hostmagic release")
                                        .clicked()
                                {
                                    self.active_modal = Some(ActiveModal::Update);
                                }
                            });

                            let running =
                                snap.projects.iter().filter(|pr| pr.status == "running").count();
                            let domains: usize = snap
                                .projects
                                .iter()
                                .map(|pr| pr.services.len())
                                .sum::<usize>()
                                + snap.custom_routes.len();
                            ui.label(mixed_numeric_job(
                                &format!(
                                    "Local Domain Router & Process Supervisor  ·  {running} active · {domains} domains"
                                ),
                                body_font(11.5),
                                display_font(15.0),
                                p.ink_muted,
                                p.ink_secondary,
                            ));
                        });
                        let actual_h = inner.response.rect.height();
                        if (actual_h - prev_text_h).abs() > 0.5 {
                            ui.ctx().data_mut(|d| d.insert_temp(text_h_id, actual_h));
                            ui.ctx().request_repaint();
                        }
                    });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);

                        if primary_btn(ui, "+ Add Project", p).clicked() {
                            self.active_modal = Some(ActiveModal::AddProject {
                                path_input: String::new(),
                                start_now: true,
                            });
                        }

                        if secondary_btn(ui, "+ Custom Route", p).clicked() {
                            self.active_modal = Some(ActiveModal::AddRoute {
                                project_name: "custom".into(),
                                service_name: "app".into(),
                                domain: String::new(),
                                target_port: String::new(),
                                service_type: "custom".into(),
                            });
                        }

                        let (theme_icon, theme_tooltip) = match snap.settings.theme {
                            AppTheme::Light => (ControlIcon::Moon, "Switch to Dark Mode"),
                            AppTheme::Dark => (ControlIcon::Sun, "Switch to Light Mode"),
                        };
                        if icon_action_btn(
                            ui,
                            theme_icon,
                            theme_tooltip,
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            self.toggle_theme(ui.ctx(), &snap.settings);
                        }

                        if icon_action_btn(
                            ui,
                            ControlIcon::Config,
                            "Settings",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            self.open_preferences_modal(&snap.settings);
                        }
                    });
                });
            });

        ui.spacing_mut().item_spacing = saved_item_spacing;
        draw_horizontal_rule(ui, 1.0, p.border_rule);

        // Row 2: Search + Expand/Collapse + System Actions
        Frame::new()
            .fill(p.surface_alt)
            .inner_margin(Margin::symmetric(20, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);

                    let search_edit = TextEdit::singleline(&mut self.search_query)
                        .hint_text("Search projects, domains, ports, paths...")
                        .desired_width(270.0)
                        .margin(Margin::symmetric(8, 5));
                    let search_resp = ui.add(search_edit);
                    if self.focus_search {
                        search_resp.request_focus();
                        self.focus_search = false;
                    }

                    if !self.search_query.is_empty() && secondary_btn(ui, "Clear", p).clicked() {
                        self.search_query.clear();
                    }

                    let all_expanded = !snap.projects.is_empty()
                        && snap
                            .projects
                            .iter()
                            .all(|pr| self.expanded_projects.contains(&pr.name));
                    let toggle_lbl = if all_expanded {
                        "Collapse All"
                    } else {
                        "Expand All"
                    };
                    if secondary_btn(ui, toggle_lbl, p).clicked() {
                        if all_expanded {
                            self.expanded_projects.clear();
                        } else {
                            for pr in &snap.projects {
                                self.expanded_projects.insert(pr.name.clone());
                            }
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);

                        let boot_label = if snap.autostart_enabled {
                            "Boot: ON"
                        } else {
                            "Boot: OFF"
                        };
                        let boot_btn = egui::Button::new(
                            RichText::new(boot_label)
                                .size(12.0)
                                .monospace()
                                .strong()
                                .color(if snap.autostart_enabled {
                                    p.live_ink
                                } else {
                                    p.ink_secondary
                                }),
                        )
                        .fill(if snap.autostart_enabled {
                            p.live_bg
                        } else {
                            p.control_bg
                        })
                        .stroke(Stroke::new(
                            1.5,
                            if snap.autostart_enabled {
                                p.live_border
                            } else {
                                p.border_strong
                            },
                        ))
                        .corner_radius(CornerRadius::ZERO);
                        if ui.add(boot_btn).clicked() {
                            self.backend
                                .send(AppCommand::ToggleAutostart(!snap.autostart_enabled));
                        }

                        if secondary_btn(ui, "Restart Running", p).clicked() {
                            self.backend.send(AppCommand::RestartAll);
                        }

                        if secondary_btn(ui, "Flush DNS & Sync", p).clicked() {
                            self.backend.send(AppCommand::FlushDnsAndSync);
                        }

                        if secondary_btn(ui, "Hosts File", p).clicked() {
                            self.backend.send(AppCommand::OpenHostsFile);
                        }
                    });
                });
            });

        draw_horizontal_rule(ui, 1.5, p.border_strong);
    }

    fn render_kpi_strip(&self, ui: &mut Ui, snap: &AppSnapshot, p: &ConcretePalette) {
        let domain_count: usize = snap
            .projects
            .iter()
            .map(|proj| proj.services.len())
            .sum::<usize>()
            + snap.custom_routes.len();
        let running_count = snap
            .projects
            .iter()
            .filter(|proj| proj.status == "running")
            .count();
        let total_projects = snap.projects.len();
        let (gw_port_str, oauth_port_str) = match &snap.mode {
            GatewayMode::Primary {
                port,
                oauth_port,
                pfctl_active,
            } => (
                if *pfctl_active {
                    ":80".into()
                } else {
                    format!(":{port}")
                },
                format!(":{oauth_port}"),
            ),
            GatewayMode::AttachedCli { port, oauth_port } => {
                (format!(":{port}"), format!(":{oauth_port}"))
            }
            _ => (
                format!(":{}", snap.settings.gateway_port),
                format!(":{}", snap.settings.oauth_port),
            ),
        };

        let width = ui.available_width().max(320.0);
        let height = 78.0;
        let (strip_rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());

        let col_w = strip_rect.width() / 4.0;
        {
            let painter = ui.painter();
            painter.rect_filled(strip_rect, 0.0, p.surface);
            painter.line_segment(
                [
                    pos2(strip_rect.left(), strip_rect.bottom()),
                    pos2(strip_rect.right(), strip_rect.bottom()),
                ],
                Stroke::new(1.5, p.border_strong),
            );
            for i in 1..4 {
                let x0 = strip_rect.left() + col_w * i as f32;
                painter.line_segment(
                    [
                        pos2(x0, strip_rect.top() + 8.0),
                        pos2(x0, strip_rect.bottom() - 8.0),
                    ],
                    Stroke::new(1.0, p.border_rule),
                );
            }
        }

        let metrics: [(&str, String, String, Color32); 4] = [
            (
                "DOMAINS",
                domain_count.to_string(),
                format!(
                    "{} managed + {} custom",
                    domain_count.saturating_sub(snap.custom_routes.len()),
                    snap.custom_routes.len()
                ),
                p.ink,
            ),
            (
                "RUNNING STACKS",
                running_count.to_string(),
                format!("of {total_projects} known projects"),
                if running_count > 0 { p.live_ink } else { p.ink },
            ),
            (
                "GATEWAY PORT",
                gw_port_str,
                "HTTP & WebSocket proxy".to_string(),
                p.accent,
            ),
            (
                "OAUTH BRIDGE",
                oauth_port_str,
                "RFC 6749 callback redirect".to_string(),
                p.ink,
            ),
        ];

        for (i, (title, value, sub, val_color)) in metrics.iter().enumerate() {
            let x0 = strip_rect.left() + col_w * i as f32;
            let x1 = strip_rect.left() + col_w * (i + 1) as f32;
            let cell_rect =
                Rect::from_min_max(pos2(x0, strip_rect.top()), pos2(x1, strip_rect.bottom()))
                    .shrink2(vec2(18.0, 9.0));
            let mut cell_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(cell_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            cell_ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
            cell_ui.label(
                RichText::new(*title)
                    .monospace()
                    .size(10.5)
                    .strong()
                    .color(p.ink_muted),
            );
            cell_ui.label(
                RichText::new(value)
                    .font(display_font(31.0))
                    .color(*val_color),
            );
            cell_ui.label(mixed_numeric_job(
                sub,
                body_font(11.0),
                display_font(14.5),
                p.ink_secondary,
                p.ink_secondary,
            ));
        }
    }

    fn render_projects_section(&mut self, ui: &mut Ui, snap: &AppSnapshot, p: &ConcretePalette) {
        let q = self.search_query.trim().to_ascii_lowercase();
        let filtered: Vec<&DashboardProjectInfo> = snap
            .projects
            .iter()
            .filter(|proj| {
                if q.is_empty() {
                    return true;
                }
                proj.name.to_ascii_lowercase().contains(&q)
                    || proj.path.to_ascii_lowercase().contains(&q)
                    || proj.services.iter().any(|s| {
                        s.name.to_ascii_lowercase().contains(&q)
                            || s.domain.to_ascii_lowercase().contains(&q)
                            || s.live_port.is_some_and(|pt| pt.to_string().contains(&q))
                    })
            })
            .collect();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "PROJECTS & SERVICES ({} / {})",
                    filtered.len(),
                    snap.projects.len()
                ))
                .font(display_font(17.0))
                .color(p.ink_secondary),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("Sources: ~/.hostmagic/projects.json + system hosts")
                        .monospace()
                        .size(11.0)
                        .color(p.ink_muted),
                );
            });
        });
        ui.add_space(8.0);

        if filtered.is_empty() {
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.5, p.border_strong))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(Margin::symmetric(24, 32))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        let msg = if snap.projects.is_empty() {
                            "No Hostmagic projects found in ~/.hostmagic/projects.json or system hosts blocks."
                        } else {
                            "No projects match the active search filter."
                        };
                        ui.label(RichText::new(msg).font(display_font(20.0)).color(p.ink));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Import a local repository folder or run `hm init` inside your project.")
                                .size(12.5)
                                .color(p.ink_secondary),
                        );
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if !self.search_query.is_empty() {
                                if secondary_btn(ui, "Reset Filter", p).clicked() {
                                    self.search_query.clear();
                                }
                            } else if primary_btn(ui, "+ Add Project", p).clicked() {
                                self.active_modal = Some(ActiveModal::AddProject {
                                    path_input: String::new(),
                                    start_now: true,
                                });
                            }
                        });
                    });
                });
            return;
        }

        for proj in filtered {
            self.render_project_card(ui, proj, snap, p);
            ui.add_space(8.0);
        }
    }

    fn render_project_card(
        &mut self,
        ui: &mut Ui,
        proj: &DashboardProjectInfo,
        snap: &AppSnapshot,
        p: &ConcretePalette,
    ) {
        let is_running = proj.status == "running";
        let is_expanded = self.expanded_projects.contains(&proj.name);
        let accent_bar = proj
            .color
            .as_deref()
            .and_then(parse_hex_color)
            .unwrap_or(if is_running {
                p.live_border
            } else {
                p.border_strong
            });
        let icon_id = proj.icon.as_deref().unwrap_or("box");

        let card_border = if is_running {
            Stroke::new(1.5, p.live_border)
        } else {
            Stroke::new(1.0, p.border_strong)
        };

        let gw_port = match &snap.mode {
            GatewayMode::Primary {
                port, pfctl_active, ..
            } => {
                if *pfctl_active {
                    80
                } else {
                    *port
                }
            }
            GatewayMode::AttachedCli { port, .. } => *port,
            _ => snap.settings.gateway_port,
        };

        let frame_resp = Frame::new()
            .fill(p.surface)
            .stroke(card_border)
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin {
                left: 16,
                right: 14,
                top: 8,
                bottom: 8,
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // Single-row Header: Chevron + Icon + Name + Badges + Inline Path/URL + Right Buttons
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);

                    if chevron_toggle_btn(ui, is_expanded, p).clicked() {
                        if is_expanded {
                            self.expanded_projects.remove(&proj.name);
                        } else {
                            self.expanded_projects.insert(proj.name.clone());
                        }
                    }

                    // Framed vector icon tile
                    let (icon_tile_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                    ui.painter().rect_filled(icon_tile_rect, 0.0, p.surface_alt);
                    ui.painter().rect_stroke(
                        icon_tile_rect,
                        0.0,
                        Stroke::new(1.0, p.border_rule),
                        StrokeKind::Inside,
                    );
                    let mut icon_ui =
                        ui.new_child(UiBuilder::new().max_rect(icon_tile_rect.shrink(6.0)));
                    paint_project_icon(
                        &mut icon_ui,
                        icon_id,
                        18.0,
                        if is_running { p.ink } else { p.ink_secondary },
                    );

                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(&proj.name)
                                    .font(display_font(21.0))
                                    .color(p.ink),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        if is_expanded {
                            self.expanded_projects.remove(&proj.name);
                        } else {
                            self.expanded_projects.insert(proj.name.clone());
                        }
                    }

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        if is_running {
                            badge_chip(ui, "● RUNNING", p.live_bg, p.live_ink, p.live_border);
                            if proj.owner.as_deref() == Some("cli") {
                                badge_chip(ui, "CLI", p.fe_bg, p.fe_ink, p.border_strong);
                            }
                        } else {
                            badge_chip(ui, "STOPPED", p.stop_bg, p.stop_ink, p.border_rule);
                        }

                        badge_chip(
                            ui,
                            &format!("{} SVC", proj.services.len()),
                            p.surface_alt,
                            p.ink_secondary,
                            p.border_rule,
                        );

                        if proj.autostart {
                            badge_chip(ui, "AUTO", p.warn_bg, p.warn_ink, p.border_rule);
                        }
                    });

                    let right_reserve = if is_running {
                        218.0
                    } else if proj.path.is_empty() {
                        112.0
                    } else {
                        146.0
                    };
                    let budget_w = (ui.available_width() - right_reserve).max(0.0);
                    let preview_url = (!is_expanded)
                        .then(|| proj.services.first())
                        .flatten()
                        .map(|svc| format_service_url(&svc.domain, gw_port));

                    if budget_w >= 80.0 {
                        let url_reserve = preview_url
                            .as_ref()
                            .map(|u| u.chars().count() as f32 * 7.2 + 28.0)
                            .unwrap_or(0.0);
                        let path_budget_w = (budget_w - url_reserve).max(0.0);
                        let max_path_chars =
                            ((path_budget_w - 8.0) / 7.1).floor().max(0.0) as usize;

                        let mut showed_left_info = false;
                        if proj.path.is_empty() {
                            if path_budget_w >= 135.0 {
                                ui.label(
                                    RichText::new("Unlinked (system hosts)")
                                        .size(11.5)
                                        .color(p.ink_muted),
                                )
                                .on_hover_text(
                                    "Discovered from system hosts file (unlinked folder)",
                                );
                                showed_left_info = true;
                            }
                        } else if max_path_chars >= 12 {
                            ui.label(
                                RichText::new(truncate_middle(&proj.path, max_path_chars.min(80)))
                                    .monospace()
                                    .size(11.5)
                                    .color(p.ink_muted),
                            )
                            .on_hover_text(&proj.path);
                            showed_left_info = true;
                        }

                        if let Some(url) = preview_url
                            && budget_w >= url_reserve
                        {
                            if showed_left_info {
                                ui.label(RichText::new("·").size(11.5).color(p.ink_muted));
                            }
                            if ui
                                .link(RichText::new(&url).monospace().size(11.5).color(p.accent))
                                .clicked()
                            {
                                let _ = open::that(&url);
                            }
                        }
                    }

                    // Right icon action bar
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);

                        if icon_action_btn(
                            ui,
                            ControlIcon::Config,
                            "Configure project",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            self.active_modal = Some(ActiveModal::Customize {
                                project_name: proj.name.clone(),
                                icon: icon_id.to_string(),
                                color_hex: proj.color.clone().unwrap_or_default(),
                                autostart: proj.autostart,
                                is_running,
                            });
                        }

                        if proj.path.is_empty() {
                            if icon_action_btn(
                                ui,
                                ControlIcon::LinkFolder,
                                "Link project folder",
                                IconBtnStyle::Secondary,
                                p,
                            )
                            .clicked()
                                && let Some(folder) = rfd::FileDialog::new()
                                    .set_title("Link Project Folder")
                                    .pick_folder()
                            {
                                self.backend.send(AppCommand::AddOrInitProject {
                                    path: folder,
                                    start_now: false,
                                });
                            }
                        } else if icon_action_btn(
                            ui,
                            ControlIcon::Ide,
                            "Open in IDE",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            self.active_modal = Some(ActiveModal::OpenIde {
                                project_name: proj.name.clone(),
                                project_path: proj.path.clone(),
                                search: String::new(),
                            });
                        }

                        if icon_action_btn(
                            ui,
                            ControlIcon::Logs,
                            "View live logs",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            let target = proj.name.clone();
                            self.active_modal = Some(ActiveModal::Logs {
                                target: target.clone(),
                                auto_scroll: true,
                            });
                            self.backend.send(AppCommand::SelectLogTarget(Some(target)));
                        }

                        if is_running {
                            if icon_action_btn(
                                ui,
                                ControlIcon::Stop,
                                "Stop project",
                                IconBtnStyle::Danger,
                                p,
                            )
                            .clicked()
                            {
                                self.backend.send(AppCommand::StopProject {
                                    name: proj.name.clone(),
                                });
                            }
                            if icon_action_btn(
                                ui,
                                ControlIcon::Restart,
                                "Restart project",
                                IconBtnStyle::Secondary,
                                p,
                            )
                            .clicked()
                            {
                                self.backend.send(AppCommand::RestartProject {
                                    name: proj.name.clone(),
                                });
                            }

                            let tunnel_key = proj.name.trim().to_ascii_lowercase();
                            let tunnel_state = snap
                                .tunnels
                                .get(&tunnel_key)
                                .cloned()
                                .unwrap_or(TunnelState::Idle);
                            let (tunnel_style, tunnel_tip) = match &tunnel_state {
                                TunnelState::Connected { public_url, .. } => (
                                    IconBtnStyle::Primary,
                                    format!("Public Tunnel Live: {public_url} (Click to manage)"),
                                ),
                                TunnelState::DownloadingBinary { .. } | TunnelState::Connecting => {
                                    (
                                        IconBtnStyle::Primary,
                                        "Starting Public Tunnel...".to_string(),
                                    )
                                }
                                _ => (
                                    IconBtnStyle::Secondary,
                                    "Share via Public Tunnel (1-Click)".to_string(),
                                ),
                            };
                            if icon_action_btn(
                                ui,
                                ControlIcon::Tunnel,
                                &tunnel_tip,
                                tunnel_style,
                                p,
                            )
                            .clicked()
                            {
                                let default_slug = match &tunnel_state {
                                    TunnelState::Connected { slug, .. } => slug.clone(),
                                    _ => proj.name.to_ascii_lowercase(),
                                };
                                if snap.cloud_auth.is_some()
                                    && matches!(
                                        tunnel_state,
                                        TunnelState::Idle | TunnelState::Error(_)
                                    )
                                {
                                    self.backend.send(AppCommand::StartTunnel {
                                        project_name: proj.name.clone(),
                                        desired_slug: None,
                                    });
                                }
                                self.active_modal = Some(ActiveModal::TunnelSetup {
                                    project_name: proj.name.clone(),
                                    slug_input: default_slug,
                                });
                            }
                        } else if !proj.path.is_empty()
                            && icon_action_btn(
                                ui,
                                ControlIcon::Play,
                                "Start project",
                                IconBtnStyle::Primary,
                                p,
                            )
                            .clicked()
                        {
                            self.backend.send(AppCommand::StartProject {
                                name_or_path: proj.name.clone(),
                            });
                        }
                    });
                });

                if is_expanded {
                    let tunnel_key = proj.name.trim().to_ascii_lowercase();
                    if let Some(TunnelState::Connected {
                        public_url, slug, ..
                    }) = snap.tunnels.get(&tunnel_key)
                    {
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(p.live_bg)
                            .stroke(Stroke::new(1.0, p.live_border))
                            .corner_radius(CornerRadius::ZERO)
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                    badge_chip(
                                        ui,
                                        "PUBLIC TUNNEL",
                                        p.live_border,
                                        Color32::WHITE,
                                        p.live_border,
                                    );
                                    if ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(public_url)
                                                    .font(mono_font(12.0))
                                                    .color(p.live_ink),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        let _ = open::that(public_url);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if secondary_btn(ui, "Manage", p).clicked() {
                                            self.active_modal = Some(ActiveModal::TunnelSetup {
                                                project_name: proj.name.clone(),
                                                slug_input: slug.clone(),
                                            });
                                        }
                                        if secondary_btn(ui, "Copy", p).clicked() {
                                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                                let _ = cb.set_text(public_url.clone());
                                            }
                                            self.backend.notify(
                                                NotificationKind::Info,
                                                format!("Copied {public_url}"),
                                            );
                                        }
                                    });
                                });
                            });
                    }
                    ui.add_space(8.0);
                    self.render_services_table(ui, proj, gw_port, p);
                }
            });

        // Paint full-height 5px project accent stripe on the left edge of the entire card!
        let card_rect = frame_resp.response.rect;
        let stripe_rect =
            Rect::from_min_max(card_rect.min, pos2(card_rect.min.x + 5.0, card_rect.max.y));
        ui.painter().rect_filled(stripe_rect, 0.0, accent_bar);
    }

    fn render_services_table(
        &mut self,
        ui: &mut Ui,
        proj: &DashboardProjectInfo,
        gw_port: u16,
        p: &ConcretePalette,
    ) {
        if proj.services.is_empty() {
            return;
        }

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border_rule))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                let total_w = ui.available_width().max(480.0);

                // Table header row
                let hdr_h = 28.0;
                let (hdr_rect, _) = ui.allocate_exact_size(vec2(total_w, hdr_h), Sense::hover());
                ui.painter().rect_filled(hdr_rect, 0.0, p.surface_alt);
                ui.painter().line_segment(
                    [
                        pos2(hdr_rect.left(), hdr_rect.bottom()),
                        pos2(hdr_rect.right(), hdr_rect.bottom()),
                    ],
                    Stroke::new(1.0, p.border_rule),
                );

                let (c_svc, c_role, c_dom, c_port, c_cmd, c_act) = service_table_columns(hdr_rect);
                draw_col_header(ui, c_svc, "SERVICE", p);
                draw_col_header(ui, c_role, "ROLE", p);
                draw_col_header(ui, c_dom, "LOCAL DOMAIN", p);
                draw_col_header(ui, c_port, "PORT", p);
                draw_col_header(ui, c_cmd, "COMMAND", p);
                draw_col_header(ui, c_act, "OUTPUT", p);

                for (idx, svc) in proj.services.iter().enumerate() {
                    let row_h = 36.0;
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(total_w, row_h), Sense::hover());
                    if idx > 0 {
                        ui.painter().line_segment(
                            [
                                pos2(row_rect.left(), row_rect.top()),
                                pos2(row_rect.right(), row_rect.top()),
                            ],
                            Stroke::new(1.0, p.border_rule),
                        );
                    }
                    if ui.rect_contains_pointer(row_rect) {
                        ui.painter().rect_filled(row_rect, 0.0, p.surface_hover);
                    }

                    let (c_svc, c_role, c_dom, c_port, c_cmd, c_act) =
                        service_table_columns(row_rect);

                    // Service Name
                    let mut u = child_row_ui(ui, c_svc);
                    u.label(RichText::new(&svc.name).size(13.0).strong().color(p.ink));

                    // Role Badge
                    let mut u = child_row_ui(ui, c_role);
                    let (role_lbl, r_bg, r_ink) = match svc.service_type {
                        ServiceType::Frontend => ("FRONTEND", p.fe_bg, p.fe_ink),
                        ServiceType::Backend => ("BACKEND", p.be_bg, p.be_ink),
                        ServiceType::Custom => ("CUSTOM", p.surface_alt, p.ink_secondary),
                    };
                    badge_chip(&mut u, role_lbl, r_bg, r_ink, p.border_rule);

                    // Clickable Domain URL + Copy button
                    let mut u = child_row_ui(ui, c_dom);
                    let open_url = format_service_url(&svc.domain, gw_port);
                    if u.add(egui::Link::new(
                        RichText::new(&open_url)
                            .monospace()
                            .size(12.5)
                            .color(p.accent),
                    ))
                    .clicked()
                    {
                        let _ = open::that(&open_url);
                    }
                    if u.add(
                        egui::Button::new(
                            RichText::new("Copy")
                                .size(10.5)
                                .monospace()
                                .color(p.ink_muted),
                        )
                        .fill(p.surface_alt)
                        .stroke(Stroke::new(1.0, p.border_rule))
                        .corner_radius(CornerRadius::ZERO),
                    )
                    .clicked()
                        && let Ok(mut cb) = arboard::Clipboard::new()
                    {
                        let _ = cb.set_text(&open_url);
                        self.backend
                            .notify(NotificationKind::Info, format!("Copied {open_url}"));
                    }

                    // Port
                    let mut u = child_row_ui(ui, c_port);
                    let port_txt = svc
                        .live_port
                        .or(svc.port)
                        .map(|pt| format!(":{pt}"))
                        .unwrap_or_else(|| "—".into());
                    u.label(RichText::new(port_txt).font(display_font(17.0)).color(
                        if svc.live_port.is_some() && proj.status == "running" {
                            p.live_ink
                        } else {
                            p.ink_secondary
                        },
                    ));

                    // Command
                    let mut u = child_row_ui(ui, c_cmd);
                    u.label(
                        RichText::new(truncate_end(&svc.command, 24))
                            .monospace()
                            .size(11.5)
                            .color(p.ink_muted),
                    )
                    .on_hover_text(&svc.command);

                    // Logs action
                    let mut u = child_row_ui(ui, c_act);
                    if secondary_btn(&mut u, "Logs", p).clicked() {
                        let target = svc.domain.clone();
                        self.active_modal = Some(ActiveModal::Logs {
                            target: target.clone(),
                            auto_scroll: true,
                        });
                        self.backend.send(AppCommand::SelectLogTarget(Some(target)));
                    }
                }
            });
    }

    fn render_custom_routes_section(&self, ui: &mut Ui, snap: &AppSnapshot, p: &ConcretePalette) {
        if snap.custom_routes.is_empty() {
            return;
        }
        ui.label(
            RichText::new(format!(
                "STANDALONE CUSTOM ROUTES ({})",
                snap.custom_routes.len()
            ))
            .font(display_font(17.0))
            .color(p.ink_secondary),
        );
        ui.add_space(8.0);

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.5, p.border_strong))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("custom_routes_grid")
                    .num_columns(5)
                    .spacing([20.0, 8.0])
                    .show(ui, |ui| {
                        for cr in &snap.custom_routes {
                            ui.label(
                                RichText::new(&cr.project_name)
                                    .font(display_font(18.0))
                                    .color(p.ink),
                            );
                            ui.label(
                                RichText::new(&cr.service_name)
                                    .size(12.5)
                                    .color(p.ink_secondary),
                            );
                            let url = format!("http://{}", cr.domain);
                            if ui
                                .link(
                                    RichText::new(&cr.domain)
                                        .monospace()
                                        .size(12.5)
                                        .color(p.accent),
                                )
                                .clicked()
                            {
                                let _ = open::that(&url);
                            }
                            ui.label(
                                RichText::new(format!("127.0.0.1:{}", cr.target_port))
                                    .font(display_font(16.5))
                                    .color(p.ink_secondary),
                            );
                            if danger_outline_btn(ui, "Delete", p).clicked() {
                                self.backend.send(AppCommand::DeleteCustomRoute {
                                    domain: cr.domain.clone(),
                                    project_name: cr.project_name.clone(),
                                });
                            }
                            ui.end_row();
                        }
                    });
            });
    }

    fn render_external_hosts_section(
        &mut self,
        ui: &mut Ui,
        snap: &AppSnapshot,
        p: &ConcretePalette,
    ) {
        if snap.external_hosts.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            if chevron_toggle_btn(ui, self.show_external_hosts, p).clicked() {
                self.show_external_hosts = !self.show_external_hosts;
            }
            ui.label(
                RichText::new(format!(
                    "OTHER SYSTEM HOSTS ENTRIES — READ-ONLY ({})",
                    snap.external_hosts.len()
                ))
                .font(display_font(17.0))
                .color(p.ink_secondary),
            );
            ui.label(
                RichText::new("(outside # BEGIN hostmagic blocks)")
                    .size(11.5)
                    .color(p.ink_muted),
            );
        });

        if !self.show_external_hosts {
            return;
        }
        ui.add_space(6.0);

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border_strong))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Grid::new("external_hosts_grid")
                    .num_columns(3)
                    .spacing([24.0, 6.0])
                    .show(ui, |ui| {
                        for entry in &snap.external_hosts {
                            let url = format!("http://{}", entry.domain);
                            if ui
                                .link(
                                    RichText::new(&entry.domain)
                                        .monospace()
                                        .size(12.5)
                                        .color(p.accent),
                                )
                                .clicked()
                            {
                                let _ = open::that(&url);
                            }
                            ui.label(
                                RichText::new(&entry.ip)
                                    .font(display_font(16.5))
                                    .color(p.ink_secondary),
                            );
                            ui.label(
                                RichText::new(entry.comment.as_deref().unwrap_or("—"))
                                    .size(11.5)
                                    .color(p.ink_muted),
                            );
                            ui.end_row();
                        }
                    });
            });
    }

    fn render_active_modal(
        &mut self,
        ctx: &egui::Context,
        snap: &AppSnapshot,
        p: &ConcretePalette,
    ) {
        let Some(mut modal) = self.active_modal.take() else {
            return;
        };
        let mut keep_open = true;
        let mut next_modal: Option<ActiveModal> = None;

        // Subtle modal scrim across viewport
        let screen_rect = ctx.content_rect();
        egui::Area::new(egui::Id::unique("hm_modal_scrim"))
            .order(Order::Middle)
            .fixed_pos(screen_rect.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen_rect.size(), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    0.0,
                    Color32::from_black_alpha(match snap.settings.theme {
                        AppTheme::Light => 70,
                        AppTheme::Dark => 145,
                    }),
                );
            });

        let modal_frame = Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(2.0, p.border_strong))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::same(16));

        match &mut modal {
            ActiveModal::Logs {
                target,
                auto_scroll,
            } => {
                egui::Window::new(format!("Service Logs — {target}"))
                    .title_bar(false)
                    .collapsible(false)
                    .resizable(true)
                    .default_size([800.0, 480.0])
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        let header_w = ui.available_width().max(320.0);
                        let (header_rect, _) =
                            ui.allocate_exact_size(vec2(header_w, 30.0), Sense::hover());

                        let mut left_ui = ui.new_child(
                            UiBuilder::new()
                                .max_rect(header_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        left_ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        if icon_action_btn(
                            &mut left_ui,
                            ControlIcon::Copy,
                            "Copy logs",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            let clean: Vec<String> = snap
                                .active_logs
                                .iter()
                                .map(|l| strip_ansi_clean(l))
                                .collect();
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(clean.join("\n"));
                                self.backend
                                    .notify(NotificationKind::Success, "Logs copied to clipboard.");
                            }
                        }
                        if icon_action_btn(
                            &mut left_ui,
                            ControlIcon::Clear,
                            "Clear logs",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            self.backend.send(AppCommand::ClearLogs(target.clone()));
                        }

                        let title_rect = header_rect.shrink2(vec2(72.0, 0.0));
                        let title_text = format!("Service Logs — {target}");
                        let mut title_ui =
                            ui.new_child(UiBuilder::new().max_rect(title_rect).layout(
                                Layout::centered_and_justified(egui::Direction::LeftToRight),
                            ));
                        title_ui.add(
                            egui::Label::new(
                                RichText::new(&title_text)
                                    .font(display_font(22.0))
                                    .color(p.ink),
                            )
                            .truncate(),
                        );

                        let mut right_ui = ui.new_child(
                            UiBuilder::new()
                                .max_rect(header_rect)
                                .layout(Layout::right_to_left(Align::Center)),
                        );
                        if icon_action_btn(
                            &mut right_ui,
                            ControlIcon::Close,
                            "Close",
                            IconBtnStyle::Secondary,
                            p,
                        )
                        .clicked()
                        {
                            keep_open = false;
                        }

                        draw_horizontal_rule(ui, 1.0, p.border_rule);
                        ui.checkbox(auto_scroll, "Auto-scroll");
                        Frame::new()
                            .fill(p.term_bg)
                            .stroke(Stroke::new(1.5, p.border_strong))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                let mut scroll = ScrollArea::vertical()
                                    .max_height(380.0)
                                    .auto_shrink([false, false]);
                                if *auto_scroll {
                                    scroll = scroll.stick_to_bottom(true);
                                }
                                scroll.show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    if snap.active_logs.is_empty() {
                                        ui.label(
                                            RichText::new("Waiting for service output...")
                                                .monospace()
                                                .color(p.ink_muted),
                                        );
                                    } else {
                                        let job = parse_ansi_to_layout_job(
                                            &snap.active_logs,
                                            &FontId::monospace(12.0),
                                            p.term_ink,
                                        );
                                        ui.label(job);
                                    }
                                });
                            });
                    });
                if !keep_open {
                    self.backend.send(AppCommand::SelectLogTarget(None));
                }
            }
            ActiveModal::Customize {
                project_name,
                icon,
                color_hex,
                autostart,
                is_running,
            } => {
                egui::Window::new(format!("Configure Project — {project_name}"))
                    .collapsible(false)
                    .resizable(false)
                    .default_width(500.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new("Project Icon")
                                .font(display_font(17.0))
                                .color(p.ink),
                        );
                        ui.add_space(4.0);
                        egui::Grid::new("icon_picker_grid")
                            .num_columns(8)
                            .spacing([6.0, 6.0])
                            .show(ui, |ui| {
                                for (idx, (id, label)) in
                                    available_project_icons().iter().enumerate()
                                {
                                    let active = icon == id;
                                    let resp = ui
                                        .add_sized(
                                            [42.0, 34.0],
                                            egui::Button::new("")
                                                .fill(if active {
                                                    p.accent.gamma_multiply(0.18)
                                                } else {
                                                    p.control_bg
                                                })
                                                .stroke(Stroke::new(
                                                    if active { 2.0 } else { 1.0 },
                                                    if active { p.accent } else { p.border_strong },
                                                ))
                                                .corner_radius(CornerRadius::ZERO),
                                        )
                                        .on_hover_text(*label);
                                    let icon_rect = Rect::from_center_size(
                                        resp.rect.center(),
                                        Vec2::splat(16.0),
                                    );
                                    let mut child_ui =
                                        ui.new_child(UiBuilder::new().max_rect(icon_rect));
                                    paint_project_icon(&mut child_ui, id, 16.0, p.ink);
                                    if resp.clicked() {
                                        *icon = (*id).to_string();
                                    }
                                    if (idx + 1) % 8 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });

                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("Accent Color")
                                .font(display_font(17.0))
                                .color(p.ink),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for (name, hex) in preset_swatches() {
                                let col = parse_hex_color(hex).unwrap_or(p.accent);
                                let selected = color_hex.eq_ignore_ascii_case(hex);
                                let btn = egui::Button::new("")
                                    .fill(col)
                                    .stroke(Stroke::new(
                                        if selected { 2.5 } else { 1.0 },
                                        if selected { p.ink } else { p.border_strong },
                                    ))
                                    .corner_radius(CornerRadius::ZERO)
                                    .min_size(Vec2::new(26.0, 26.0));
                                if ui.add(btn).on_hover_text(*name).clicked() {
                                    *color_hex = (*hex).to_string();
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Hex:").color(p.ink_secondary));
                            ui.text_edit_singleline(color_hex);
                            if secondary_btn(ui, "Reset", p).clicked() {
                                color_hex.clear();
                            }
                        });

                        ui.add_space(10.0);
                        ui.checkbox(
                            autostart,
                            "Start project automatically when Hostmagic launches",
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.add_enabled_ui(!*is_running, |ui| {
                                let del_resp = icon_text_btn(
                                    ui,
                                    ControlIcon::Clear,
                                    "Delete Project",
                                    IconBtnStyle::Danger,
                                    p,
                                )
                                .on_disabled_hover_text("Stop the project before deleting it.");
                                if del_resp.clicked() {
                                    next_modal = Some(ActiveModal::ConfirmDeleteProject {
                                        project_name: project_name.clone(),
                                        icon: icon.clone(),
                                        color_hex: color_hex.clone(),
                                        autostart: *autostart,
                                        is_running: *is_running,
                                    });
                                    keep_open = false;
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Check,
                                    "Save Changes",
                                    IconBtnStyle::Primary,
                                    p,
                                )
                                .clicked()
                                {
                                    self.backend.send(AppCommand::SaveProjectCustomize {
                                        name: project_name.clone(),
                                        icon: Some(icon.clone()),
                                        color: Some(color_hex.clone()),
                                        autostart: *autostart,
                                    });
                                    keep_open = false;
                                }
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Close,
                                    "Cancel",
                                    IconBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            ActiveModal::AddProject {
                path_input,
                start_now,
            } => {
                egui::Window::new("Add / Initialize Project")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(500.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new("Select a project directory (creates .hostmagic.json automatically if missing):")
                                .color(p.ink_secondary),
                        );
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.add(
                                TextEdit::singleline(path_input)
                                    .hint_text("C:\\path\\to\\project")
                                    .desired_width(360.0),
                            );
                            if secondary_btn(ui, "Browse...", p).clicked()
                                && let Some(folder) = rfd::FileDialog::new()
                                    .set_title("Select Project Folder")
                                    .pick_folder()
                            {
                                *path_input = folder.to_string_lossy().to_string();
                            }
                        });
                        ui.add_space(8.0);
                        ui.checkbox(
                            start_now,
                            "Start project services immediately after importing",
                        );
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_btn(ui, "Import Project", p).clicked()
                                    && !path_input.trim().is_empty()
                                {
                                    self.backend.send(AppCommand::AddOrInitProject {
                                        path: PathBuf::from(path_input.trim()),
                                        start_now: *start_now,
                                    });
                                    keep_open = false;
                                }
                                if secondary_btn(ui, "Cancel", p).clicked() {
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            ActiveModal::AddRoute {
                project_name,
                service_name,
                domain,
                target_port,
                service_type,
            } => {
                egui::Window::new("Add Standalone Custom Route")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(430.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        egui::Grid::new("add_route_form")
                            .num_columns(2)
                            .spacing([14.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Project:");
                                ui.text_edit_singleline(project_name);
                                ui.end_row();
                                ui.label("Service:");
                                ui.text_edit_singleline(service_name);
                                ui.end_row();
                                ui.label("Domain:");
                                ui.add(TextEdit::singleline(domain).hint_text("docs.test"));
                                ui.end_row();
                                ui.label("Target Port:");
                                ui.add(
                                    TextEdit::singleline(target_port)
                                        .hint_text("5173")
                                        .font(display_font(17.0)),
                                );
                                ui.end_row();
                                ui.label("Role Type:");
                                egui::ComboBox::from_id_salt("route_type_combo")
                                    .selected_text(service_type.as_str())
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            service_type,
                                            "custom".into(),
                                            "custom",
                                        );
                                        ui.selectable_value(
                                            service_type,
                                            "frontend".into(),
                                            "frontend",
                                        );
                                        ui.selectable_value(
                                            service_type,
                                            "backend".into(),
                                            "backend",
                                        );
                                    });
                                ui.end_row();
                            });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if primary_btn(ui, "Add Route", p).clicked() {
                                    if let Ok(port_num) = target_port.trim().parse::<u16>()
                                        && !domain.trim().is_empty()
                                    {
                                        self.backend.send(AppCommand::AddCustomRoute(
                                            make_custom_route_entry(
                                                project_name,
                                                service_name,
                                                domain,
                                                port_num,
                                                service_type,
                                            ),
                                        ));
                                        keep_open = false;
                                    } else {
                                        self.backend.notify(
                                            NotificationKind::Warn,
                                            "Enter a valid domain and numeric port.",
                                        );
                                    }
                                }
                                if secondary_btn(ui, "Cancel", p).clicked() {
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            ActiveModal::OpenIde {
                project_name,
                project_path,
                search,
            } => {
                egui::Window::new(format!("Open {project_name} in IDE / Terminal"))
                    .collapsible(false)
                    .resizable(true)
                    .default_size([600.0, 460.0])
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            let close_reserve = 88.0;
                            let filter_w = (ui.available_width() - close_reserve).max(180.0);
                            ui.add(
                                TextEdit::singleline(search)
                                    .hint_text("Filter IDEs and terminals...")
                                    .desired_width(filter_w),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Close,
                                    "Close",
                                    IconBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    keep_open = false;
                                }
                            });
                        });
                        ui.add_space(8.0);
                        let q = search.trim().to_ascii_lowercase();
                        let max_scroll_h = 380.0;
                        ScrollArea::vertical()
                            .max_height(max_scroll_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let items: Vec<_> = supported_ides()
                                    .iter()
                                    .filter(|i| {
                                        q.is_empty()
                                            || i.name.to_ascii_lowercase().contains(&q)
                                            || i.id.contains(&q)
                                    })
                                    .collect();
                                if items.is_empty() {
                                    ui.label(
                                        RichText::new("No matching IDEs or terminals.")
                                            .size(12.5)
                                            .color(p.ink_muted),
                                    );
                                    return;
                                }

                                let gap = 6.0;
                                let row_h = 26.0;
                                let min_col_w = 158.0;
                                let cols_for = |w: f32| {
                                    ((w + gap) / (min_col_w + gap)).floor().clamp(1.0, 4.0) as usize
                                };
                                let full_w = ui.available_width().max(220.0);
                                let est_cols = cols_for(full_w);
                                let est_rows = items.len().div_ceil(est_cols);
                                let needs_scroll = (est_rows as f32) * row_h
                                    + (est_rows.saturating_sub(1) as f32) * gap
                                    > max_scroll_h;
                                let avail_w = if needs_scroll {
                                    (full_w - 12.0).max(200.0)
                                } else {
                                    full_w
                                };
                                let cols = cols_for(avail_w);
                                let col_w = ((avail_w - gap * (cols.saturating_sub(1) as f32))
                                    / (cols as f32))
                                    .floor();

                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                                    for chunk in items.chunks(cols) {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
                                            for ide in chunk {
                                                if ide_picker_btn(ui, ide, col_w, p).clicked() {
                                                    self.backend.send(AppCommand::OpenIde {
                                                        ide_id: ide.id.to_string(),
                                                        project_name: project_name.clone(),
                                                        path: project_path.clone(),
                                                    });
                                                    keep_open = false;
                                                }
                                            }
                                        });
                                    }
                                });
                            });
                    });
            }
            ActiveModal::Preferences {
                gateway_port,
                oauth_port,
                start_minimized,
                auto_check_updates,
                debug_mode,
                debug_tunnel_target,
            } => {
                egui::Window::new("Hostmagic Preferences")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(430.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        egui::Grid::new("prefs_form")
                            .num_columns(2)
                            .spacing([14.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Gateway Port:");
                                ui.add(TextEdit::singleline(gateway_port).font(display_font(17.0)));
                                ui.end_row();
                                ui.label("OAuth Bridge Port:");
                                ui.add(TextEdit::singleline(oauth_port).font(display_font(17.0)));
                                ui.end_row();
                            });
                        ui.add_space(10.0);
                        ui.checkbox(start_minimized, "Start minimized to tray on launch");
                        ui.checkbox(
                            auto_check_updates,
                            "Check for updates automatically on launch",
                        );
                        ui.add_space(8.0);
                        draw_horizontal_rule(ui, 1.0, p.border_rule);
                        ui.add_space(8.0);
                        ui.checkbox(debug_mode, "Debug mode (use local tunnel server)");
                        if *debug_mode {
                            ui.add_space(4.0);
                            ui.indent("debug_tunnel_target_indent", |ui| {
                                ui.label(
                                    RichText::new("Tunnel server target:")
                                        .font(mono_font(11.0))
                                        .color(p.ink_muted),
                                );
                                ui.horizontal(|ui| {
                                    ui.radio_value(
                                        debug_tunnel_target,
                                        DebugTunnelTarget::HostmagicTest,
                                        "http://hostmagic.test",
                                    );
                                    ui.radio_value(
                                        debug_tunnel_target,
                                        DebugTunnelTarget::Localhost3000,
                                        "http://localhost:3000",
                                    );
                                });
                            });
                        }
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Check,
                                    "Save & Apply",
                                    IconBtnStyle::Primary,
                                    p,
                                )
                                .clicked()
                                {
                                    if let (Ok(gw), Ok(oa)) = (
                                        gateway_port.trim().parse::<u16>(),
                                        oauth_port.trim().parse::<u16>(),
                                    ) {
                                        let mut updated = snap.settings.clone();
                                        updated.gateway_port = gw;
                                        updated.oauth_port = oa;
                                        updated.close_to_tray = false;
                                        updated.start_minimized = *start_minimized;
                                        updated.auto_check_updates = *auto_check_updates;
                                        updated.debug_mode = *debug_mode;
                                        updated.debug_tunnel_target = *debug_tunnel_target;
                                        self.backend.send(AppCommand::SaveAppSettings(updated));
                                        keep_open = false;
                                    } else {
                                        self.backend.notify(
                                            NotificationKind::Warn,
                                            "Ports must be 1..65535.",
                                        );
                                    }
                                }
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Close,
                                    "Cancel",
                                    IconBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            ActiveModal::ConfirmDeleteProject {
                project_name,
                icon,
                color_hex,
                autostart,
                is_running,
            } => {
                egui::Window::new("Delete Project")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(430.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.label(
                            RichText::new(format!("Delete \"{project_name}\" from Hostmagic?"))
                                .font(display_font(21.0))
                                .color(p.ink),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "This removes the project from your Hostmagic registry and clears its system hosts entries. Local project files on disk will not be deleted.",
                            )
                            .size(12.5)
                            .color(p.ink_secondary),
                        );
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Clear,
                                    "Delete Project",
                                    IconBtnStyle::Danger,
                                    p,
                                )
                                .clicked()
                                {
                                    self.backend.send(AppCommand::ForgetProject {
                                        name: project_name.clone(),
                                    });
                                    keep_open = false;
                                }
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Close,
                                    "Cancel",
                                    IconBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    next_modal = Some(ActiveModal::Customize {
                                        project_name: project_name.clone(),
                                        icon: icon.clone(),
                                        color_hex: color_hex.clone(),
                                        autostart: *autostart,
                                        is_running: *is_running,
                                    });
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            ActiveModal::About => {
                egui::Window::new("About Hostmagic")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(430.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(14.0, 0.0);
                            paint_brand_logo(ui, 56.0, p.accent, p.border_strong);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 3.0);
                                ui.label(
                                    RichText::new(format!(
                                        "Hostmagic v{}",
                                        env!("CARGO_PKG_VERSION")
                                    ))
                                    .font(display_font(24.0))
                                    .color(p.ink),
                                );
                                ui.label(
                                    RichText::new(
                                        "Native Rust Local Domain Router, Reverse Proxy & OAuth 2.0 Bridge",
                                    )
                                    .size(12.0)
                                    .color(p.ink_secondary),
                                );
                                ui.label(mixed_numeric_job(
                                    &format!(
                                        "Gateway :{}  ·  OAuth :{}  ·  MIT License",
                                        snap.settings.gateway_port, snap.settings.oauth_port
                                    ),
                                    mono_font(11.0),
                                    display_font(15.0),
                                    p.ink_muted,
                                    p.ink_secondary,
                                ));
                            });
                        });
                        ui.add_space(12.0);
                        draw_horizontal_rule(ui, 1.0, p.border_rule);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui
                                .link(
                                    RichText::new("github.com/obeduri/hostmagic-rust")
                                        .monospace()
                                        .size(12.0)
                                        .color(p.accent),
                                )
                                .clicked()
                            {
                                let _ = open::that("https://github.com/obeduri/hostmagic-rust");
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Close,
                                    "Close",
                                    IconBtnStyle::Primary,
                                    p,
                                )
                                .clicked()
                                {
                                    keep_open = false;
                                }
                                if icon_text_btn(
                                    ui,
                                    ControlIcon::Restart,
                                    "Check for Updates",
                                    IconBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    self.backend.send(AppCommand::CheckForUpdates { manual: true });
                                    next_modal = Some(ActiveModal::Update);
                                    keep_open = false;
                                }
                            });
                        });
                    });
            }
            ActiveModal::Update => {
                let has_notes = matches!(
                    &snap.update_state,
                    UpdateState::Available(avail) if !avail.notes.is_empty()
                );
                let viewport_size = ctx.content_rect().size();
                let target_width = if has_notes {
                    (viewport_size.x - 72.0).clamp(440.0, 620.0)
                } else {
                    470.0
                };
                let notes_max_height = (viewport_size.y * 0.42).clamp(160.0, 320.0);

                egui::Window::new("Software Update")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(target_width)
                    .max_width(target_width)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        ui.set_width(target_width);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(12.0, 0.0);
                            paint_brand_logo(ui, 44.0, p.accent, p.border_strong);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                                ui.label(
                                    RichText::new("Hostmagic Updater")
                                        .font(display_font(22.0))
                                        .color(p.ink),
                                );
                                ui.label(mixed_numeric_job(
                                    &format!("Installed version v{}", env!("CARGO_PKG_VERSION")),
                                    body_font(12.0),
                                    display_font(15.0),
                                    p.ink_secondary,
                                    p.ink,
                                ));
                            });
                        });
                        ui.add_space(12.0);
                        draw_horizontal_rule(ui, 1.0, p.border_rule);
                        ui.add_space(10.0);

                        match &snap.update_state {
                            UpdateState::Idle => {
                                ui.label(
                                    RichText::new(
                                        "Check GitHub Releases (obeduri/hostmagic-rust) for a newer version.",
                                    )
                                    .size(12.5)
                                    .color(p.ink_secondary),
                                );
                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Restart,
                                            "Check Now",
                                            IconBtnStyle::Primary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            self.backend
                                                .send(AppCommand::CheckForUpdates { manual: true });
                                        }
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Close,
                                            "Close",
                                            IconBtnStyle::Secondary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            keep_open = false;
                                        }
                                    });
                                });
                            }
                            UpdateState::Checking => {
                                ui.label(
                                    RichText::new("Checking GitHub Releases for updates...")
                                        .size(12.5)
                                        .color(p.ink_secondary),
                                );
                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Close,
                                            "Close",
                                            IconBtnStyle::Secondary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            keep_open = false;
                                        }
                                    });
                                });
                            }
                            UpdateState::UpToDate { current_version } => {
                                ui.label(mixed_numeric_job(
                                    &format!("You are up to date (v{current_version})."),
                                    body_font(13.0),
                                    display_font(16.0),
                                    p.live_ink,
                                    p.live_ink,
                                ));
                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Restart,
                                            "Check Again",
                                            IconBtnStyle::Secondary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            self.backend
                                                .send(AppCommand::CheckForUpdates { manual: true });
                                        }
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Close,
                                            "Close",
                                            IconBtnStyle::Primary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            keep_open = false;
                                        }
                                    });
                                });
                            }
                            UpdateState::Available(avail) => {
                                ui.label(
                                    RichText::new(format!("New release available: v{}", avail.version))
                                        .font(display_font(21.0))
                                        .color(p.accent),
                                );
                                let size_mb = if avail.asset.size > 0 {
                                    format!("  ·  {:.1} MB", avail.asset.size as f64 / (1024.0 * 1024.0))
                                } else {
                                    String::new()
                                };
                                let sha_note = if avail.checksum_asset_url.is_some() {
                                    "  ·  SHA-256 verified"
                                } else {
                                    ""
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "{}{}{}",
                                        avail.asset.name, size_mb, sha_note
                                    ))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.ink_muted),
                                );
                                if !avail.notes.is_empty() {
                                    ui.add_space(8.0);
                                    Frame::new()
                                        .fill(p.surface_alt)
                                        .stroke(Stroke::new(1.0, p.border_rule))
                                        .corner_radius(CornerRadius::ZERO)
                                        .inner_margin(Margin::same(12))
                                        .show(ui, |ui| {
                                            ScrollArea::vertical()
                                                .id_salt(("update_release_notes", &avail.tag_name))
                                                .max_height(notes_max_height)
                                                .show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    render_markdown(
                                                        ui,
                                                        ("release_notes_md", &avail.tag_name),
                                                        &avail.notes,
                                                        p,
                                                    );
                                                });
                                        });
                                }
                                ui.add_space(14.0);
                                let action_label = match avail.install_kind {
                                    hostmagic_core::updater::UpdateInstallKind::ManualDownload => {
                                        "Download Package"
                                    }
                                    _ => "Download & Install",
                                };
                                ui.horizontal(|ui| {
                                    if ui
                                        .link(
                                            RichText::new("View Release Notes")
                                                .size(12.0)
                                                .color(p.accent),
                                        )
                                        .clicked()
                                    {
                                        let _ = open::that(&avail.html_url);
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Check,
                                            action_label,
                                            IconBtnStyle::Primary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            self.backend.send(AppCommand::DownloadAndInstallUpdate(
                                                avail.clone(),
                                            ));
                                        }
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Close,
                                            "Later",
                                            IconBtnStyle::Secondary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            keep_open = false;
                                        }
                                    });
                                });
                            }
                            UpdateState::Downloading {
                                version,
                                downloaded_bytes,
                                total_bytes,
                            } => {
                                let frac = total_bytes
                                    .filter(|&t| t > 0)
                                    .map(|t| (*downloaded_bytes as f32 / t as f32).clamp(0.0, 1.0))
                                    .unwrap_or(0.0);
                                let status_str = if let Some(total) = total_bytes {
                                    format!(
                                        "Downloading v{version}... {:.1} MB / {:.1} MB",
                                        *downloaded_bytes as f64 / (1024.0 * 1024.0),
                                        *total as f64 / (1024.0 * 1024.0)
                                    )
                                } else {
                                    format!(
                                        "Downloading v{version}... {:.1} MB",
                                        *downloaded_bytes as f64 / (1024.0 * 1024.0)
                                    )
                                };
                                ui.label(RichText::new(status_str).size(12.5).color(p.ink));
                                ui.add_space(6.0);
                                let bar_w = ui.available_width().max(200.0);
                                let (bar_rect, _) =
                                    ui.allocate_exact_size(vec2(bar_w, 12.0), Sense::hover());
                                ui.painter().rect_filled(bar_rect, 0.0, p.surface_alt);
                                if frac > 0.0 {
                                    let fill = Rect::from_min_size(
                                        bar_rect.min,
                                        vec2(bar_rect.width() * frac, bar_rect.height()),
                                    );
                                    ui.painter().rect_filled(fill, 0.0, p.accent);
                                }
                                ui.painter().rect_stroke(
                                    bar_rect,
                                    0.0,
                                    Stroke::new(1.5, p.border_strong),
                                    StrokeKind::Inside,
                                );
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("Verifying SHA-256 checksum on completion...")
                                        .size(11.5)
                                        .color(p.ink_muted),
                                );
                            }
                            UpdateState::Installing { version } => {
                                ui.label(
                                    RichText::new(format!(
                                        "Launching verified v{version} installer and restarting Hostmagic..."
                                    ))
                                    .size(13.0)
                                    .color(p.live_ink),
                                );
                            }
                            UpdateState::Error(msg) => {
                                ui.label(
                                    RichText::new(format!("Update check failed: {msg}"))
                                        .size(12.5)
                                        .color(p.danger),
                                );
                                ui.add_space(14.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Restart,
                                            "Retry",
                                            IconBtnStyle::Primary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            self.backend
                                                .send(AppCommand::CheckForUpdates { manual: true });
                                        }
                                        if icon_text_btn(
                                            ui,
                                            ControlIcon::Close,
                                            "Close",
                                            IconBtnStyle::Secondary,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            keep_open = false;
                                        }
                                    });
                                });
                            }
                        }
                    });
            }
            ActiveModal::TunnelSetup {
                project_name,
                slug_input,
            } => {
                let key = project_name.trim().to_ascii_lowercase();
                let state = snap.tunnels.get(&key).cloned().unwrap_or(TunnelState::Idle);
                egui::Window::new(format!("Public Tunnel — {project_name}"))
                    .collapsible(false)
                    .resizable(false)
                    .default_width(510.0)
                    .frame(modal_frame)
                    .order(Order::Foreground)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .show(ctx, |ui| {
                        if let Some(ref auth) = snap.cloud_auth {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Signed in as {}", auth.user_email))
                                        .font(mono_font(11.5))
                                        .color(p.ink_secondary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if secondary_btn(ui, "Sign Out", p).clicked() {
                                        self.backend.send(AppCommand::SignOutCloud);
                                    }
                                });
                            });
                            ui.add_space(8.0);
                            draw_horizontal_rule(ui, 1.0, p.border_rule);
                            ui.add_space(10.0);

                            match &state {
                                TunnelState::DownloadingBinary {
                                    downloaded_bytes,
                                    total_bytes,
                                } => {
                                    let mb_done = *downloaded_bytes as f64 / (1024.0 * 1024.0);
                                    let progress_txt = match total_bytes {
                                        Some(t) if *t > 0 => format!(
                                            "Downloading cloudflared ({mb_done:.1} / {:.1} MB)...",
                                            *t as f64 / (1024.0 * 1024.0)
                                        ),
                                        _ => format!("Downloading cloudflared ({mb_done:.1} MB)..."),
                                    };
                                    ui.label(
                                        RichText::new(progress_txt)
                                            .font(mono_font(12.0))
                                            .color(p.accent),
                                    );
                                }
                                TunnelState::Connecting => {
                                    ui.label(
                                        RichText::new("Establishing encrypted Cloudflare tunnel...")
                                            .font(mono_font(12.0))
                                            .color(p.accent),
                                    );
                                }
                                TunnelState::Connected {
                                    slug,
                                    public_url,
                                    oauth_callback_url,
                                    auth_v5_callback_url,
                                    local_port,
                                } => {
                                    ui.horizontal(|ui| {
                                        badge_chip(
                                            ui,
                                            "● TUNNEL LIVE",
                                            p.live_bg,
                                            p.live_ink,
                                            p.live_border,
                                        );
                                        ui.label(
                                            RichText::new(format!("localhost:{local_port}"))
                                                .font(mono_font(11.5))
                                                .color(p.ink_muted),
                                        );
                                    });
                                    ui.add_space(8.0);

                                    ui.label(
                                        RichText::new("PUBLIC URL")
                                            .font(mono_font(10.5))
                                            .color(p.ink_muted),
                                    );
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(public_url)
                                                .font(mono_font(12.5))
                                                .color(p.accent),
                                        );
                                        if secondary_btn(ui, "Copy", p).clicked() {
                                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                                let _ = cb.set_text(public_url.clone());
                                            }
                                            self.backend.notify(
                                                NotificationKind::Info,
                                                format!("Copied {public_url}"),
                                            );
                                        }
                                        if secondary_btn(ui, "Open", p).clicked() {
                                            let _ = open::that(public_url);
                                        }
                                    });

                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("OAUTH CALLBACK BASE (NEXTAUTH v4)")
                                            .font(mono_font(10.5))
                                            .color(p.ink_muted),
                                    );
                                    ui.horizontal(|ui| {
                                        let v4_hint = format!("{oauth_callback_url}/google");
                                        ui.label(
                                            RichText::new(&v4_hint)
                                                .font(mono_font(11.5))
                                                .color(p.ink),
                                        );
                                        if secondary_btn(ui, "Copy", p).clicked() {
                                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                                let _ = cb.set_text(v4_hint.clone());
                                            }
                                            self.backend.notify(
                                                NotificationKind::Info,
                                                "Copied NextAuth v4 callback URL.",
                                            );
                                        }
                                    });

                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "Auth.js v5 callback: {auth_v5_callback_url}/google"
                                        ))
                                        .font(mono_font(10.5))
                                        .color(p.ink_muted),
                                    );

                                    if slug_input.is_empty() {
                                        *slug_input = slug.clone();
                                    }
                                }
                                TunnelState::Error(err) => {
                                    ui.label(
                                        RichText::new(format!("Error: {err}"))
                                            .font(mono_font(11.5))
                                            .color(p.accent),
                                    );
                                }
                                TunnelState::Idle => {
                                    ui.label(
                                        RichText::new("Tunnel is idle. Click Start Tunnel to expose this app.")
                                            .font(body_font(12.5))
                                            .color(p.ink_secondary),
                                    );
                                }
                            }

                            ui.add_space(12.0);
                            draw_horizontal_rule(ui, 1.0, p.border_rule);
                            ui.add_space(10.0);

                            ui.horizontal(|ui| {
                                if matches!(state, TunnelState::Connected { .. })
                                    && icon_text_btn(
                                        ui,
                                        ControlIcon::Stop,
                                        "Stop Tunnel",
                                        IconBtnStyle::Danger,
                                        p,
                                    )
                                    .clicked()
                                {
                                    self.backend.send(AppCommand::StopTunnel {
                                        project_name: project_name.clone(),
                                    });
                                }

                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                    if icon_text_btn(
                                        ui,
                                        ControlIcon::Close,
                                        "Close",
                                        IconBtnStyle::Secondary,
                                        p,
                                    )
                                    .clicked()
                                    {
                                        keep_open = false;
                                    }
                                    let action_label = if matches!(state, TunnelState::Connected { .. }) {
                                        "Restart Tunnel"
                                    } else {
                                        "Start Tunnel"
                                    };
                                    if icon_text_btn(
                                        ui,
                                        ControlIcon::Tunnel,
                                        action_label,
                                        IconBtnStyle::Primary,
                                        p,
                                    )
                                    .clicked()
                                    {
                                        self.backend.send(AppCommand::StartTunnel {
                                            project_name: project_name.clone(),
                                            desired_slug: None,
                                        });
                                    }
                                });
                            });
                        } else {
                            ui.label(
                                RichText::new("HostMagic Account Required")
                                    .font(display_font(20.0))
                                    .color(p.ink),
                            );
                            ui.add_space(6.0);
                            let active_host = if snap.settings.debug_mode {
                                snap.settings.debug_tunnel_target.display_host()
                            } else {
                                "hostmagic.app"
                            };
                            ui.label(
                                RichText::new(format!(
                                    "Sign in with Google on {active_host} to activate 1-click public Cloudflare tunnels."
                                ))
                                    .font(body_font(12.5))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(12.0);
                            if snap.cloud_login_in_progress {
                                ui.label(
                                    RichText::new("Waiting for Google sign-in in your browser...")
                                        .font(mono_font(12.0))
                                        .color(p.accent),
                                );
                            }
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                    if icon_text_btn(
                                        ui,
                                        ControlIcon::Close,
                                        "Cancel",
                                        IconBtnStyle::Secondary,
                                        p,
                                    )
                                    .clicked()
                                    {
                                        keep_open = false;
                                    }
                                    if icon_text_btn(
                                        ui,
                                        ControlIcon::Tunnel,
                                        "Sign in with Google",
                                        IconBtnStyle::Primary,
                                        p,
                                    )
                                    .clicked()
                                    {
                                        self.backend.send(AppCommand::StartCloudLogin);
                                    }
                                });
                            });
                        }
                    });
            }
        }

        if let Some(replacement) = next_modal {
            self.active_modal = Some(replacement);
        } else if keep_open {
            self.active_modal = Some(modal);
        }
    }
}

impl eframe::App for HostmagicDesktopApp {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        let c = visuals.panel_fill;
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_tray_and_wake_events(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let snap = self.snapshot_clone();
        self.handle_close_request(&ctx, &snap);
        self.render_dashboard_ui(ui, &snap);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.shutting_down {
            self.shutting_down = true;
            self.backend.send(AppCommand::Shutdown);
        }
    }
}

fn format_service_url(domain: &str, gw_port: u16) -> String {
    if gw_port == 80 {
        format!("http://{domain}")
    } else {
        format!("http://{domain}:{gw_port}")
    }
}

fn draw_horizontal_rule(ui: &mut Ui, thickness: f32, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, thickness), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color);
}

fn service_table_columns(row_rect: Rect) -> (Rect, Rect, Rect, Rect, Rect, Rect) {
    let w = row_rect.width().max(480.0);
    let svc_w = (w * 0.14).clamp(90.0, 140.0);
    let role_w = 96.0;
    let port_w = 78.0;
    let act_w = 78.0;
    let cmd_w = (w * 0.20).clamp(110.0, 210.0);
    let dom_w = (w - svc_w - role_w - port_w - cmd_w - act_w).max(130.0);

    let x0 = row_rect.left();
    let x1 = x0 + svc_w;
    let x2 = x1 + role_w;
    let x3 = x2 + dom_w;
    let x4 = x3 + port_w;
    let x5 = x4 + cmd_w;
    let x6 = row_rect.right();

    let cell = |l: f32, r: f32| {
        Rect::from_min_max(pos2(l, row_rect.top()), pos2(r, row_rect.bottom()))
            .shrink2(vec2(10.0, 4.0))
    };
    (
        cell(x0, x1),
        cell(x1, x2),
        cell(x2, x3),
        cell(x3, x4),
        cell(x4, x5),
        cell(x5, x6),
    )
}

fn draw_col_header(ui: &mut Ui, rect: Rect, title: &str, p: &ConcretePalette) {
    let mut u = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    u.label(
        RichText::new(title)
            .monospace()
            .size(10.5)
            .strong()
            .color(p.ink_muted),
    );
}

fn child_row_ui(ui: &mut Ui, rect: Rect) -> Ui {
    let mut u = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    u.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
    u
}

fn chevron_toggle_btn(ui: &mut Ui, expanded: bool, p: &ConcretePalette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let bg = if resp.hovered() {
        p.surface_hover
    } else {
        p.surface_alt
    };
    let border = if resp.hovered() {
        p.border_hover
    } else {
        p.border_rule
    };
    ui.painter().rect_filled(rect, 0.0, bg);
    ui.painter()
        .rect_stroke(rect, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);

    let c = rect.center();
    let r = 4.2;
    let pts: [Pos2; 3] = if expanded {
        [
            pos2(c.x - r, c.y - r * 0.45),
            pos2(c.x + r, c.y - r * 0.45),
            pos2(c.x, c.y + r * 0.75),
        ]
    } else {
        [
            pos2(c.x - r * 0.45, c.y - r),
            pos2(c.x + r * 0.75, c.y),
            pos2(c.x - r * 0.45, c.y + r),
        ]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        pts.to_vec(),
        p.ink,
        Stroke::NONE,
    ));
    resp
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 10 {
        return s.to_string();
    }
    let keep_left = max_chars / 2 - 2;
    let keep_right = max_chars - keep_left - 3;
    let left: String = s.chars().take(keep_left).collect();
    let right: String = s.chars().skip(count - keep_right).collect();
    format!("{left}...{right}")
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 4 {
        return s.to_string();
    }
    let left: String = s.chars().take(max_chars - 3).collect();
    format!("{left}...")
}

fn primary_btn(ui: &mut Ui, label: &str, p: &ConcretePalette) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(12.5)
                .strong()
                .color(p.primary_ink),
        )
        .fill(p.primary_bg)
        .stroke(Stroke::new(1.5, p.border_strong))
        .corner_radius(CornerRadius::ZERO),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn secondary_btn(ui: &mut Ui, label: &str, p: &ConcretePalette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).color(p.ink))
            .fill(p.control_bg)
            .stroke(Stroke::new(1.5, p.border_strong))
            .corner_radius(CornerRadius::ZERO),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IconBtnStyle {
    Primary,
    Secondary,
    Danger,
}

fn icon_btn_colors(
    style: IconBtnStyle,
    hovered: bool,
    enabled: bool,
    p: &ConcretePalette,
) -> (Color32, Color32, Color32) {
    let (bg, border, fg) = match style {
        IconBtnStyle::Primary => (
            if hovered {
                p.primary_bg.lerp_to_gamma(p.primary_ink, 0.14)
            } else {
                p.primary_bg
            },
            if hovered {
                p.border_hover
            } else {
                p.border_strong
            },
            p.primary_ink,
        ),
        IconBtnStyle::Secondary => (
            if hovered {
                p.surface_hover
            } else {
                p.control_bg
            },
            if hovered {
                p.border_hover
            } else {
                p.border_strong
            },
            p.ink,
        ),
        IconBtnStyle::Danger => (
            if hovered {
                p.danger.gamma_multiply(0.18)
            } else {
                p.danger_bg
            },
            p.danger,
            p.danger,
        ),
    };
    if enabled {
        (bg, border, fg)
    } else {
        (
            bg.gamma_multiply(0.55),
            border.gamma_multiply(0.45),
            fg.gamma_multiply(0.45),
        )
    }
}

fn icon_action_btn(
    ui: &mut Ui,
    icon: ControlIcon,
    tooltip: &str,
    style: IconBtnStyle,
    p: &ConcretePalette,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::splat(28.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let (bg, border, fg) = icon_btn_colors(style, resp.hovered(), enabled, p);

    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, bg);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, border), StrokeKind::Inside);
    paint_control_icon(painter, rect.shrink(6.5), icon, fg);

    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip)
}

fn icon_text_btn(
    ui: &mut Ui,
    icon: ControlIcon,
    label: &str,
    style: IconBtnStyle,
    p: &ConcretePalette,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let (_, _, fg) = icon_btn_colors(style, false, enabled, p);

    let pad = ui.spacing().button_padding;
    let icon_sz = 13.5;
    let gap = 6.0;
    let mut rich = RichText::new(label).size(12.5).color(fg);
    if matches!(style, IconBtnStyle::Primary | IconBtnStyle::Danger) {
        rich = rich.strong();
    }
    let galley = egui::WidgetText::from(rich).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let size = vec2(
        pad.x * 2.0 + icon_sz + gap + galley.size().x,
        (pad.y * 2.0 + galley.size().y.max(icon_sz)).max(24.0),
    );
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let (bg, border, fg) = icon_btn_colors(style, resp.hovered(), enabled, p);

    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, bg);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, border), StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + pad.x, rect.center().y - icon_sz * 0.5),
        Vec2::splat(icon_sz),
    );
    paint_control_icon(painter, icon_rect, icon, fg);
    let text_pos = pos2(
        icon_rect.right() + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, fg);

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn ide_picker_btn(
    ui: &mut Ui,
    ide: &IdeDefinition,
    width: f32,
    p: &ConcretePalette,
) -> egui::Response {
    let height = 26.0;
    let pad_x = 8.0;
    let gap = 6.0;
    let (cat_lbl, cat_fg) = match ide.category {
        IdeCategory::Primary => ("PRIMARY", p.accent),
        IdeCategory::Ai => ("AI", p.live_ink),
        IdeCategory::Jetbrains => ("JETBRAINS", p.ink_muted),
        IdeCategory::Editor => ("EDITOR", p.ink_muted),
        IdeCategory::Terminal => ("TERM", p.ink_muted),
    };
    let (_, _, fg) = icon_btn_colors(IconBtnStyle::Secondary, false, true, p);

    let cat_galley =
        egui::WidgetText::from(RichText::new(cat_lbl).monospace().size(9.5).color(cat_fg))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            );
    let name_max_w = (width - pad_x * 2.0 - cat_galley.size().x - gap).max(20.0);
    let name_galley = egui::WidgetText::from(RichText::new(ide.name).size(12.0).color(fg))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            name_max_w,
            egui::TextStyle::Button,
        );

    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let (bg, border, fg) = icon_btn_colors(IconBtnStyle::Secondary, resp.hovered(), true, p);

    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, bg);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.5, border), StrokeKind::Inside);

    painter.galley(
        pos2(
            rect.left() + pad_x,
            rect.center().y - name_galley.size().y * 0.5,
        ),
        name_galley,
        fg,
    );
    painter.galley(
        pos2(
            rect.right() - pad_x - cat_galley.size().x,
            rect.center().y - cat_galley.size().y * 0.5,
        ),
        cat_galley,
        cat_fg,
    );

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn danger_outline_btn(ui: &mut Ui, label: &str, p: &ConcretePalette) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5).strong().color(p.danger))
            .fill(p.danger_bg)
            .stroke(Stroke::new(1.5, p.danger))
            .corner_radius(CornerRadius::ZERO),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn badge_chip(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, border: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(mixed_numeric_job(
                text,
                mono_font(10.5),
                display_font(14.5),
                fg,
                fg,
            ));
        });
}
