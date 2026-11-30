use crate::backend::{AppSnapshot, GatewayMode};
use crate::theme::ConcretePalette;
use crate::tray::subscribe_menu_events;
use egui::{RichText, Ui};
use hostmagic_core::privileges::Port80Capability;
use hostmagic_core::types::AppTheme;
use std::sync::mpsc::Receiver;
#[cfg(target_os = "macos")]
use tray_icon::menu::AboutMetadata;
#[cfg(target_os = "windows")]
use tray_icon::menu::MenuTheme;
use tray_icon::menu::accelerator::{Accelerator, Code, Modifiers};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    AddProject,
    AddCustomRoute,
    OpenHostsFile,
    OpenDataFolder,
    OpenPreferences,
    MinimizeOrHide,
    Quit,
    FocusSearch,
    ClearSearch,
    ToggleTheme,
    ExpandAll,
    CollapseAll,
    ToggleExternalHosts,
    Refresh,
    RestartRunning,
    StopAllRunning,
    FlushDnsSync,
    SetupPort80,
    ToggleAutostart,
    ToggleCloseToTray,
    ToggleStartMinimized,
    CheckForUpdates,
    OpenGitHub,
    OpenAbout,
}

const ID_ADD_PROJECT: &str = "hm.menu.file.add_project";
const ID_ADD_ROUTE: &str = "hm.menu.file.add_route";
const ID_OPEN_HOSTS: &str = "hm.menu.tools.open_hosts";
const ID_OPEN_DATA: &str = "hm.menu.tools.open_data";
const ID_OPEN_PREFS: &str = "hm.menu.prefs.settings";
const ID_MINIMIZE_HIDE: &str = "hm.menu.file.minimize_hide";
const ID_QUIT: &str = "hm.menu.file.quit";
const ID_FOCUS_SEARCH: &str = "hm.menu.edit.search";
const ID_CLEAR_SEARCH: &str = "hm.menu.edit.clear_search";
const ID_TOGGLE_THEME_VIEW: &str = "hm.menu.view.dark_mode";
const ID_TOGGLE_THEME_PREF: &str = "hm.menu.prefs.dark_mode";
const ID_EXPAND_ALL: &str = "hm.menu.view.expand_all";
const ID_COLLAPSE_ALL: &str = "hm.menu.view.collapse_all";
const ID_EXTERNAL_HOSTS: &str = "hm.menu.view.external_hosts";
const ID_REFRESH: &str = "hm.menu.view.refresh";
const ID_RESTART_RUNNING: &str = "hm.menu.projects.restart_running";
const ID_STOP_ALL: &str = "hm.menu.projects.stop_all";
const ID_FLUSH_DNS: &str = "hm.menu.tools.flush_dns";
const ID_SETUP_PORT80: &str = "hm.menu.tools.setup_port80";
const ID_TOGGLE_AUTOSTART: &str = "hm.menu.prefs.autostart";
const ID_TOGGLE_CLOSE_TRAY: &str = "hm.menu.prefs.close_to_tray";
const ID_TOGGLE_START_MIN: &str = "hm.menu.prefs.start_minimized";
const ID_CHECK_UPDATES: &str = "hm.menu.help.check_updates";
const ID_OPEN_GITHUB: &str = "hm.menu.help.github";
const ID_OPEN_ABOUT: &str = "hm.menu.help.about";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MenuSyncState {
    theme: AppTheme,
    autostart: bool,
    close_to_tray: bool,
    start_minimized: bool,
    show_external_hosts: bool,
    has_projects: bool,
    has_running: bool,
    needs_port80_setup: bool,
}

pub struct AppMenuBar {
    menu: Menu,
    #[cfg(target_os = "windows")]
    hwnd: Option<isize>,
    rx: Receiver<MenuEvent>,
    view_dark_mode: CheckMenuItem,
    pref_dark_mode: Option<CheckMenuItem>,
    view_external_hosts: CheckMenuItem,
    pref_autostart: CheckMenuItem,
    pref_close_to_tray: CheckMenuItem,
    pref_start_minimized: CheckMenuItem,
    restart_running_item: MenuItem,
    stop_all_item: MenuItem,
    expand_all_item: MenuItem,
    collapse_all_item: MenuItem,
    setup_port80_item: Option<MenuItem>,
    last_state: Option<MenuSyncState>,
}

fn cmd_mod() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    }
}

fn accel(mods: Option<Modifiers>, code: Code) -> Option<Accelerator> {
    Some(Accelerator::new(
        mods.unwrap_or_else(Modifiers::empty),
        code,
    ))
}

impl AppMenuBar {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_theme: AppTheme) -> anyhow::Result<Self> {
        let menu = Menu::new();
        let m = cmd_mod();
        let ms = Some(m | Modifiers::SHIFT);
        let mo = Some(m);

        let is_dark = initial_theme == AppTheme::Dark;

        // Shared leaf items
        let add_project_item = MenuItem::with_id(
            ID_ADD_PROJECT,
            "Add Project...",
            true,
            accel(mo, Code::KeyO),
        );
        let add_route_item = MenuItem::with_id(
            ID_ADD_ROUTE,
            "Add Custom Route...",
            true,
            accel(ms, Code::KeyR),
        );
        let open_hosts_item = MenuItem::with_id(ID_OPEN_HOSTS, "Open Hosts File", true, None);
        let open_data_item =
            MenuItem::with_id(ID_OPEN_DATA, "Open Data Folder (~/.hostmagic)", true, None);
        let prefs_item =
            MenuItem::with_id(ID_OPEN_PREFS, "Settings...", true, accel(mo, Code::Comma));
        let minimize_item = MenuItem::with_id(ID_MINIMIZE_HIDE, "Hide to System Tray", true, None);
        let quit_item = MenuItem::with_id(
            ID_QUIT,
            if cfg!(target_os = "macos") {
                "Quit Hostmagic"
            } else {
                "Exit"
            },
            true,
            accel(mo, Code::KeyQ),
        );

        let search_item = MenuItem::with_id(
            ID_FOCUS_SEARCH,
            "Search Projects...",
            true,
            accel(mo, Code::KeyF),
        );
        let clear_search_item = MenuItem::with_id(ID_CLEAR_SEARCH, "Clear Search", true, None);

        let view_dark_mode = CheckMenuItem::with_id(
            ID_TOGGLE_THEME_VIEW,
            "Dark Mode",
            true,
            is_dark,
            accel(ms, Code::KeyT),
        );
        let expand_all_item = MenuItem::with_id(ID_EXPAND_ALL, "Expand All Projects", true, None);
        let collapse_all_item =
            MenuItem::with_id(ID_COLLAPSE_ALL, "Collapse All Projects", true, None);
        let view_external_hosts =
            CheckMenuItem::with_id(ID_EXTERNAL_HOSTS, "Show External Hosts", true, false, None);
        let refresh_code = if cfg!(target_os = "macos") {
            accel(mo, Code::KeyR)
        } else {
            accel(None, Code::F5)
        };
        let refresh_item = MenuItem::with_id(ID_REFRESH, "Refresh Status", true, refresh_code);

        let restart_running_item = MenuItem::with_id(
            ID_RESTART_RUNNING,
            "Restart Running Projects",
            true,
            accel(None, Code::F9),
        );
        let stop_all_item = MenuItem::with_id(ID_STOP_ALL, "Stop All Running Projects", true, None);

        let flush_dns_item = MenuItem::with_id(
            ID_FLUSH_DNS,
            "Flush DNS & Sync Hosts",
            true,
            accel(ms, Code::KeyD),
        );
        #[cfg(not(target_os = "windows"))]
        let setup_port80_item = Some(MenuItem::with_id(
            ID_SETUP_PORT80,
            if cfg!(target_os = "macos") {
                "Enable Port 80 Routing..."
            } else {
                "Grant Port 80 Capability..."
            },
            true,
            None,
        ));
        #[cfg(target_os = "windows")]
        let setup_port80_item: Option<MenuItem> = None;

        let pref_autostart = CheckMenuItem::with_id(
            ID_TOGGLE_AUTOSTART,
            "Start on System Boot",
            true,
            false,
            None,
        );
        let pref_close_to_tray = CheckMenuItem::with_id(
            ID_TOGGLE_CLOSE_TRAY,
            "Close Window to System Tray",
            true,
            true,
            None,
        );
        let pref_start_minimized = CheckMenuItem::with_id(
            ID_TOGGLE_START_MIN,
            "Start Minimized to Tray",
            true,
            false,
            None,
        );

        let check_updates_item =
            MenuItem::with_id(ID_CHECK_UPDATES, "Check for Updates...", true, None);
        let github_item = MenuItem::with_id(ID_OPEN_GITHUB, "Hostmagic on GitHub", true, None);
        let about_item = MenuItem::with_id(ID_OPEN_ABOUT, "About Hostmagic", true, None);

        #[cfg(target_os = "macos")]
        let pref_dark_mode: Option<CheckMenuItem> = None;
        #[cfg(not(target_os = "macos"))]
        let pref_dark_mode = Some(CheckMenuItem::with_id(
            ID_TOGGLE_THEME_PREF,
            "Dark Mode",
            true,
            is_dark,
            accel(ms, Code::KeyT),
        ));

        #[cfg(target_os = "macos")]
        {
            let app_menu = Submenu::new("Hostmagic", true);
            app_menu.append(&PredefinedMenuItem::about(
                Some("Hostmagic"),
                Some(AboutMetadata {
                    name: Some("Hostmagic".into()),
                    version: Some(env!("CARGO_PKG_VERSION").into()),
                    authors: Some(vec!["Obed David Pérez Uri".into()]),
                    license: Some("MIT".into()),
                    website: Some("https://github.com/obeduri/hostmagic-rust".into()),
                    ..Default::default()
                }),
            ))?;
            app_menu.append(&PredefinedMenuItem::separator())?;
            app_menu.append(&prefs_item)?;
            app_menu.append(&PredefinedMenuItem::separator())?;
            app_menu.append(&pref_autostart)?;
            app_menu.append(&pref_close_to_tray)?;
            app_menu.append(&pref_start_minimized)?;
            app_menu.append(&PredefinedMenuItem::separator())?;
            app_menu.append(&PredefinedMenuItem::services(None))?;
            app_menu.append(&PredefinedMenuItem::separator())?;
            app_menu.append(&PredefinedMenuItem::hide(None))?;
            app_menu.append(&PredefinedMenuItem::hide_others(None))?;
            app_menu.append(&PredefinedMenuItem::show_all(None))?;
            app_menu.append(&PredefinedMenuItem::separator())?;
            app_menu.append(&quit_item)?;
            menu.append(&app_menu)?;

            let file_menu = Submenu::new("File", true);
            file_menu.append(&add_project_item)?;
            file_menu.append(&add_route_item)?;
            menu.append(&file_menu)?;

            let edit_menu = Submenu::new("Edit", true);
            edit_menu.append(&PredefinedMenuItem::undo(None))?;
            edit_menu.append(&PredefinedMenuItem::redo(None))?;
            edit_menu.append(&PredefinedMenuItem::separator())?;
            edit_menu.append(&PredefinedMenuItem::cut(None))?;
            edit_menu.append(&PredefinedMenuItem::copy(None))?;
            edit_menu.append(&PredefinedMenuItem::paste(None))?;
            edit_menu.append(&PredefinedMenuItem::select_all(None))?;
            edit_menu.append(&PredefinedMenuItem::separator())?;
            edit_menu.append(&search_item)?;
            edit_menu.append(&clear_search_item)?;
            menu.append(&edit_menu)?;
        }

        #[cfg(not(target_os = "macos"))]
        {
            let file_menu = Submenu::new("&File", true);
            file_menu.append(&add_project_item)?;
            file_menu.append(&add_route_item)?;
            file_menu.append(&PredefinedMenuItem::separator())?;
            file_menu.append(&minimize_item)?;
            file_menu.append(&quit_item)?;
            menu.append(&file_menu)?;

            let edit_menu = Submenu::new("&Edit", true);
            edit_menu.append(&search_item)?;
            edit_menu.append(&clear_search_item)?;
            menu.append(&edit_menu)?;
        }

        let view_menu = Submenu::new(
            if cfg!(target_os = "macos") {
                "View"
            } else {
                "&View"
            },
            true,
        );
        view_menu.append(&view_dark_mode)?;
        view_menu.append(&PredefinedMenuItem::separator())?;
        view_menu.append(&expand_all_item)?;
        view_menu.append(&collapse_all_item)?;
        view_menu.append(&view_external_hosts)?;
        view_menu.append(&PredefinedMenuItem::separator())?;
        view_menu.append(&refresh_item)?;
        menu.append(&view_menu)?;

        let projects_menu = Submenu::new(
            if cfg!(target_os = "macos") {
                "Projects"
            } else {
                "&Projects"
            },
            true,
        );
        projects_menu.append(&restart_running_item)?;
        projects_menu.append(&stop_all_item)?;
        menu.append(&projects_menu)?;

        let tools_menu = Submenu::new(
            if cfg!(target_os = "macos") {
                "Tools"
            } else {
                "&Tools"
            },
            true,
        );
        tools_menu.append(&flush_dns_item)?;
        if let Some(ref p80) = setup_port80_item {
            tools_menu.append(p80)?;
        }
        tools_menu.append(&PredefinedMenuItem::separator())?;
        tools_menu.append(&open_hosts_item)?;
        tools_menu.append(&open_data_item)?;
        menu.append(&tools_menu)?;

        #[cfg(not(target_os = "macos"))]
        {
            let prefs_menu = Submenu::new("P&references", true);
            prefs_menu.append(&prefs_item)?;
            prefs_menu.append(&PredefinedMenuItem::separator())?;
            if let Some(ref dark_pref) = pref_dark_mode {
                prefs_menu.append(dark_pref)?;
            }
            prefs_menu.append(&pref_autostart)?;
            prefs_menu.append(&pref_close_to_tray)?;
            prefs_menu.append(&pref_start_minimized)?;
            menu.append(&prefs_menu)?;
        }

        let help_menu = Submenu::new(
            if cfg!(target_os = "macos") {
                "Help"
            } else {
                "&Help"
            },
            true,
        );
        help_menu.append(&check_updates_item)?;
        help_menu.append(&PredefinedMenuItem::separator())?;
        help_menu.append(&github_item)?;
        #[cfg(not(target_os = "macos"))]
        help_menu.append(&about_item)?;
        menu.append(&help_menu)?;

        // Avoid unused warnings on OS-conditional items
        let _ = (&minimize_item, &about_item);

        #[cfg(target_os = "windows")]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let handle = cc
                .window_handle()
                .map_err(|e| anyhow::anyhow!("window_handle unavailable: {e}"))?;
            let hwnd = match handle.as_raw() {
                RawWindowHandle::Win32(h) => h.hwnd.get(),
                _ => anyhow::bail!("Expected Win32 window handle"),
            };
            let menu_theme = match initial_theme {
                AppTheme::Dark => MenuTheme::Dark,
                AppTheme::Light => MenuTheme::Light,
            };
            unsafe { menu.init_for_hwnd_with_theme(hwnd, menu_theme)? };
            Some(hwnd)
        };

        #[cfg(target_os = "macos")]
        {
            let _ = cc;
            menu.init_for_nsapp();
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let _ = cc;
            // On Linux/BSD with eframe+winit (no GTK window), render_inapp_menubar provides the bar.
        }

        let rx = subscribe_menu_events(cc.egui_ctx.clone());

        Ok(Self {
            menu,
            #[cfg(target_os = "windows")]
            hwnd,
            rx,
            view_dark_mode,
            pref_dark_mode,
            view_external_hosts,
            pref_autostart,
            pref_close_to_tray,
            pref_start_minimized,
            restart_running_item,
            stop_all_item,
            expand_all_item,
            collapse_all_item,
            setup_port80_item,
            last_state: None,
        })
    }

    pub fn poll_actions(&self) -> Vec<MenuAction> {
        let mut actions = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            if let Some(action) = map_menu_id(&ev.id) {
                actions.push(action);
            }
        }
        actions
    }

    pub fn sync_state(&mut self, snap: &AppSnapshot, show_external_hosts: bool) {
        let has_projects = !snap.projects.is_empty();
        let has_running = snap.projects.iter().any(|p| p.status == "running");
        let pfctl_already = matches!(
            snap.mode,
            GatewayMode::Primary {
                pfctl_active: true,
                ..
            }
        );
        let needs_port80_setup =
            !pfctl_already && matches!(snap.port80_cap, Port80Capability::NeedsSetup { .. });

        let state = MenuSyncState {
            theme: snap.settings.theme,
            autostart: snap.autostart_enabled,
            close_to_tray: snap.settings.close_to_tray,
            start_minimized: snap.settings.start_minimized,
            show_external_hosts,
            has_projects,
            has_running,
            needs_port80_setup,
        };
        if self.last_state == Some(state) {
            return;
        }
        self.last_state = Some(state);

        let is_dark = state.theme == AppTheme::Dark;
        self.view_dark_mode.set_checked(is_dark);
        if let Some(ref pref_dark) = self.pref_dark_mode {
            pref_dark.set_checked(is_dark);
        }
        self.view_external_hosts
            .set_checked(state.show_external_hosts);
        self.pref_autostart.set_checked(state.autostart);
        self.pref_close_to_tray.set_checked(state.close_to_tray);
        self.pref_start_minimized.set_checked(state.start_minimized);

        self.restart_running_item.set_enabled(state.has_running);
        self.stop_all_item.set_enabled(state.has_running);
        self.expand_all_item.set_enabled(state.has_projects);
        self.collapse_all_item.set_enabled(state.has_projects);
        if let Some(ref p80) = self.setup_port80_item {
            p80.set_enabled(state.needs_port80_setup);
        }

        #[cfg(target_os = "windows")]
        if let Some(hwnd) = self.hwnd {
            let menu_theme = if is_dark {
                MenuTheme::Dark
            } else {
                MenuTheme::Light
            };
            unsafe {
                let _ = self.menu.set_theme_for_hwnd(hwnd, menu_theme);
            }
        }
        let _ = &self.menu;
    }
}

pub fn map_menu_id(id: &MenuId) -> Option<MenuAction> {
    match id.as_ref() {
        ID_ADD_PROJECT => Some(MenuAction::AddProject),
        ID_ADD_ROUTE => Some(MenuAction::AddCustomRoute),
        ID_OPEN_HOSTS => Some(MenuAction::OpenHostsFile),
        ID_OPEN_DATA => Some(MenuAction::OpenDataFolder),
        ID_OPEN_PREFS => Some(MenuAction::OpenPreferences),
        ID_MINIMIZE_HIDE => Some(MenuAction::MinimizeOrHide),
        ID_QUIT => Some(MenuAction::Quit),
        ID_FOCUS_SEARCH => Some(MenuAction::FocusSearch),
        ID_CLEAR_SEARCH => Some(MenuAction::ClearSearch),
        ID_TOGGLE_THEME_VIEW | ID_TOGGLE_THEME_PREF => Some(MenuAction::ToggleTheme),
        ID_EXPAND_ALL => Some(MenuAction::ExpandAll),
        ID_COLLAPSE_ALL => Some(MenuAction::CollapseAll),
        ID_EXTERNAL_HOSTS => Some(MenuAction::ToggleExternalHosts),
        ID_REFRESH => Some(MenuAction::Refresh),
        ID_RESTART_RUNNING => Some(MenuAction::RestartRunning),
        ID_STOP_ALL => Some(MenuAction::StopAllRunning),
        ID_FLUSH_DNS => Some(MenuAction::FlushDnsSync),
        ID_SETUP_PORT80 => Some(MenuAction::SetupPort80),
        ID_TOGGLE_AUTOSTART => Some(MenuAction::ToggleAutostart),
        ID_TOGGLE_CLOSE_TRAY => Some(MenuAction::ToggleCloseToTray),
        ID_TOGGLE_START_MIN => Some(MenuAction::ToggleStartMinimized),
        ID_CHECK_UPDATES => Some(MenuAction::CheckForUpdates),
        ID_OPEN_GITHUB => Some(MenuAction::OpenGitHub),
        ID_OPEN_ABOUT => Some(MenuAction::OpenAbout),
        _ => None,
    }
}

fn menu_row_btn(
    ui: &mut Ui,
    label: &str,
    shortcut: Option<&str>,
    enabled: bool,
    p: &ConcretePalette,
) -> bool {
    let text = if let Some(sc) = shortcut {
        format!("{label}   {sc}")
    } else {
        label.to_string()
    };
    let clicked = ui
        .add_enabled(
            enabled,
            egui::Button::new(RichText::new(text).size(12.5).color(p.ink))
                .corner_radius(egui::CornerRadius::ZERO),
        )
        .clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn menu_check_row(
    ui: &mut Ui,
    checked: bool,
    label: &str,
    shortcut: Option<&str>,
    p: &ConcretePalette,
) -> bool {
    let mark = if checked { "✓" } else { " " };
    let text = if let Some(sc) = shortcut {
        format!("[{mark}] {label}   {sc}")
    } else {
        format!("[{mark}] {label}")
    };
    let clicked = ui
        .add(
            egui::Button::new(RichText::new(text).size(12.5).color(p.ink))
                .corner_radius(egui::CornerRadius::ZERO),
        )
        .clicked();
    if clicked {
        ui.close();
    }
    clicked
}

pub fn render_inapp_menubar(
    ui: &mut Ui,
    snap: &AppSnapshot,
    show_external_hosts: bool,
    p: &ConcretePalette,
) -> Vec<MenuAction> {
    let mut actions = Vec::new();
    let has_projects = !snap.projects.is_empty();
    let has_running = snap.projects.iter().any(|pr| pr.status == "running");
    let is_dark = snap.settings.theme == AppTheme::Dark;

    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button("File", |ui| {
            if menu_row_btn(ui, "Add Project...", Some("Ctrl+O"), true, p) {
                actions.push(MenuAction::AddProject);
            }
            if menu_row_btn(ui, "Add Custom Route...", Some("Ctrl+Shift+R"), true, p) {
                actions.push(MenuAction::AddCustomRoute);
            }
            ui.separator();
            if menu_row_btn(ui, "Hide to System Tray", None, true, p) {
                actions.push(MenuAction::MinimizeOrHide);
            }
            if menu_row_btn(ui, "Exit", Some("Ctrl+Q"), true, p) {
                actions.push(MenuAction::Quit);
            }
        });

        ui.menu_button("Edit", |ui| {
            if menu_row_btn(ui, "Search Projects...", Some("Ctrl+F"), true, p) {
                actions.push(MenuAction::FocusSearch);
            }
            if menu_row_btn(ui, "Clear Search", None, true, p) {
                actions.push(MenuAction::ClearSearch);
            }
        });

        ui.menu_button("View", |ui| {
            if menu_check_row(ui, is_dark, "Dark Mode", Some("Ctrl+Shift+T"), p) {
                actions.push(MenuAction::ToggleTheme);
            }
            ui.separator();
            if menu_row_btn(ui, "Expand All Projects", None, has_projects, p) {
                actions.push(MenuAction::ExpandAll);
            }
            if menu_row_btn(ui, "Collapse All Projects", None, has_projects, p) {
                actions.push(MenuAction::CollapseAll);
            }
            if menu_check_row(ui, show_external_hosts, "Show External Hosts", None, p) {
                actions.push(MenuAction::ToggleExternalHosts);
            }
            ui.separator();
            if menu_row_btn(ui, "Refresh Status", Some("F5"), true, p) {
                actions.push(MenuAction::Refresh);
            }
        });

        ui.menu_button("Projects", |ui| {
            if menu_row_btn(ui, "Restart Running Projects", Some("F9"), has_running, p) {
                actions.push(MenuAction::RestartRunning);
            }
            if menu_row_btn(ui, "Stop All Running Projects", None, has_running, p) {
                actions.push(MenuAction::StopAllRunning);
            }
        });

        ui.menu_button("Tools", |ui| {
            if menu_row_btn(ui, "Flush DNS & Sync Hosts", Some("Ctrl+Shift+D"), true, p) {
                actions.push(MenuAction::FlushDnsSync);
            }
            let pfctl_already = matches!(
                snap.mode,
                GatewayMode::Primary {
                    pfctl_active: true,
                    ..
                }
            );
            if !pfctl_already
                && matches!(snap.port80_cap, Port80Capability::NeedsSetup { .. })
                && menu_row_btn(ui, "Grant Port 80 Capability...", None, true, p)
            {
                actions.push(MenuAction::SetupPort80);
            }
            ui.separator();
            if menu_row_btn(ui, "Open Hosts File", None, true, p) {
                actions.push(MenuAction::OpenHostsFile);
            }
            if menu_row_btn(ui, "Open Data Folder", None, true, p) {
                actions.push(MenuAction::OpenDataFolder);
            }
        });

        ui.menu_button("Preferences", |ui| {
            if menu_row_btn(ui, "Settings...", Some("Ctrl+,"), true, p) {
                actions.push(MenuAction::OpenPreferences);
            }
            ui.separator();
            if menu_check_row(ui, is_dark, "Dark Mode", Some("Ctrl+Shift+T"), p) {
                actions.push(MenuAction::ToggleTheme);
            }
            if menu_check_row(ui, snap.autostart_enabled, "Start on System Boot", None, p) {
                actions.push(MenuAction::ToggleAutostart);
            }
            if menu_check_row(
                ui,
                snap.settings.close_to_tray,
                "Close Window to System Tray",
                None,
                p,
            ) {
                actions.push(MenuAction::ToggleCloseToTray);
            }
            if menu_check_row(
                ui,
                snap.settings.start_minimized,
                "Start Minimized to Tray",
                None,
                p,
            ) {
                actions.push(MenuAction::ToggleStartMinimized);
            }
        });

        ui.menu_button("Help", |ui| {
            if menu_row_btn(ui, "Check for Updates...", None, true, p) {
                actions.push(MenuAction::CheckForUpdates);
            }
            ui.separator();
            if menu_row_btn(ui, "Hostmagic on GitHub", None, true, p) {
                actions.push(MenuAction::OpenGitHub);
            }
            if menu_row_btn(ui, "About Hostmagic", None, true, p) {
                actions.push(MenuAction::OpenAbout);
            }
        });
    });

    actions
}
