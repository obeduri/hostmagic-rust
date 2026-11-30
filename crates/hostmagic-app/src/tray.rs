use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
#[cfg(not(target_os = "macos"))]
use tray_icon::MouseButtonState;
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

static MENU_EVENT_BUS: OnceLock<Mutex<(egui::Context, Vec<Sender<MenuEvent>>)>> = OnceLock::new();

pub fn subscribe_menu_events(ctx: egui::Context) -> Receiver<MenuEvent> {
    let (tx, rx) = mpsc::channel();
    let bus = MENU_EVENT_BUS.get_or_init(|| {
        let bus = Mutex::new((ctx.clone(), Vec::new()));
        MenuEvent::set_event_handler(Some(Arc::new(|event| {
            if let Some(bus) = MENU_EVENT_BUS.get()
                && let Ok(guard) = bus.lock()
            {
                for sub in &guard.1 {
                    let _ = sub.send(event.clone());
                }
                guard.0.request_repaint();
            }
        })));
        bus
    });
    if let Ok(mut guard) = bus.lock() {
        guard.0 = ctx;
        guard.1.push(tx);
    }
    rx
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    OpenWindow,
    RestartRunning,
    FlushDnsSync,
    OpenPreferences,
    Quit,
}

pub struct HostmagicTray {
    _tray: TrayIcon,
    status_item: MenuItem,
    last_status: Mutex<String>,
    open_id: MenuId,
    restart_id: MenuId,
    flush_id: MenuId,
    prefs_id: MenuId,
    quit_id: MenuId,
    menu_rx: Receiver<MenuEvent>,
    tray_rx: Receiver<TrayIconEvent>,
}

fn load_embedded_tray_icon() -> anyhow::Result<Icon> {
    let png_bytes = include_bytes!("../../../assets/icons/hostmagic.png");
    let img = image::load_from_memory(png_bytes)?.into_rgba8();
    let (w, h) = img.dimensions();
    let rgba = img.into_raw();
    Ok(Icon::from_rgba(rgba, w, h)?)
}

impl HostmagicTray {
    pub fn new(ctx: egui::Context) -> anyhow::Result<Self> {
        let menu = Menu::new();
        let initial_status = "Hostmagic Gateway: Starting...".to_string();
        let status_item = MenuItem::new(&initial_status, false, None);
        let open_item = MenuItem::new("Open Hostmagic", true, None);
        let restart_item = MenuItem::new("Restart Running Projects", true, None);
        let flush_item = MenuItem::new("Flush DNS & Sync Hosts", true, None);
        let prefs_item = MenuItem::new("Preferences...", true, None);
        let quit_item = MenuItem::new("Quit Hostmagic", true, None);

        let open_id = open_item.id().clone();
        let restart_id = restart_item.id().clone();
        let flush_id = flush_item.id().clone();
        let prefs_id = prefs_item.id().clone();
        let quit_id = quit_item.id().clone();

        menu.append(&status_item)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&open_item)?;
        menu.append(&restart_item)?;
        menu.append(&flush_item)?;
        menu.append(&prefs_item)?;
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&quit_item)?;

        let menu_rx = subscribe_menu_events(ctx.clone());
        let (tray_tx, tray_rx) = mpsc::channel();
        let tray_tx = Mutex::new(tray_tx);

        // Install forwarding handler so tray events wake egui immediately AND are never lost
        // (setting a custom handler disables the default TrayIconEvent receiver).
        let ctx_tray = ctx;
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let Ok(tx) = tray_tx.lock() {
                let _ = tx.send(event);
            }
            ctx_tray.request_repaint();
        }));

        let icon = load_embedded_tray_icon()?;
        let mut builder = TrayIconBuilder::new()
            .with_id("hostmagic-tray")
            .with_menu(Box::new(menu))
            .with_tooltip("Hostmagic — Local Domains & Reverse Proxy")
            .with_icon(icon);

        #[cfg(not(target_os = "macos"))]
        {
            // Keep right-click for the context menu and left-click/double-click to raise the window
            // so left-clicking doesn't fight Win32 TrackPopupMenu focus.
            builder = builder.with_menu_on_left_click(false);
        }

        let tray = builder.build()?;

        Ok(Self {
            _tray: tray,
            status_item,
            last_status: Mutex::new(initial_status),
            open_id,
            restart_id,
            flush_id,
            prefs_id,
            quit_id,
            menu_rx,
            tray_rx,
        })
    }

    pub fn update_status_label(&self, text: &str) {
        if let Ok(mut last) = self.last_status.lock()
            && last.as_str() != text
        {
            *last = text.to_string();
            self.status_item.set_text(text);
        }
    }

    pub fn poll_actions(&self) -> Vec<TrayAction> {
        let mut actions = Vec::new();
        while let Ok(ev) = self.menu_rx.try_recv() {
            if let Some(action) = map_menu_id_to_action(
                &ev.id,
                &self.open_id,
                &self.restart_id,
                &self.flush_id,
                &self.prefs_id,
                &self.quit_id,
            ) {
                actions.push(action);
            }
        }
        while let Ok(ev) = self.tray_rx.try_recv() {
            if should_open_window_on_tray_event(&ev) {
                actions.push(TrayAction::OpenWindow);
            }
        }
        actions
    }
}

pub fn map_menu_id_to_action(
    id: &MenuId,
    open_id: &MenuId,
    restart_id: &MenuId,
    flush_id: &MenuId,
    prefs_id: &MenuId,
    quit_id: &MenuId,
) -> Option<TrayAction> {
    if id == open_id {
        Some(TrayAction::OpenWindow)
    } else if id == restart_id {
        Some(TrayAction::RestartRunning)
    } else if id == flush_id {
        Some(TrayAction::FlushDnsSync)
    } else if id == prefs_id {
        Some(TrayAction::OpenPreferences)
    } else if id == quit_id {
        Some(TrayAction::Quit)
    } else {
        None
    }
}

pub fn should_open_window_on_tray_event(ev: &TrayIconEvent) -> bool {
    match ev {
        TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => true,
        #[cfg(not(target_os = "macos"))]
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => true,
        _ => false,
    }
}

pub fn load_viewport_icon() -> Option<Arc<egui::IconData>> {
    let png_bytes = include_bytes!("../../../assets/icons/hostmagic.png");
    let img = image::load_from_memory(png_bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}
