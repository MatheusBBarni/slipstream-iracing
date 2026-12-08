//! The tray icon and menu (PLAT-04, PLAT-31): show or hide overlays, edit
//! mode, the layout page, profile picker, settings, logs, safe mode, quit.
//! A left click on the icon opens the layout page; the menu is on the right
//! button. The icon's colour
//! and tooltip show the connection status, so colour is not the only signal
//! (NFR-30).

use std::time::Duration;

use gpui_kit::{App, AsyncApp, Global};
use slipstream_model::snapshot::Connection;
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::controller::{controller, with_controller};

const POLL: Duration = Duration::from_millis(40);

struct Items {
    overlays: CheckMenuItem,
    edit: CheckMenuItem,
    layout: MenuItem,
    stream: CheckMenuItem,
    profiles: Vec<(MenuId, String)>,
    settings: MenuItem,
    logs: MenuItem,
    safe_mode: CheckMenuItem,
    quit: MenuItem,
}

struct TrayState {
    icon: TrayIcon,
    items: Items,
    profile_names: Vec<String>,
    active: String,
    connection: Option<Connection>,
}

impl Global for TrayState {}

/// A 32 px status dot. A placeholder until Slipstream has its own icon set:
/// swap the disc for the app icon then, keeping a status colour on it.
fn status_icon(connection: Connection) -> Option<Icon> {
    let (r, g, b) = match connection {
        Connection::Waiting => (140, 140, 150),
        Connection::Live => (46, 194, 110),
        Connection::Replay | Connection::Preview => (64, 150, 255),
    };
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    let c = (SIZE as f32 - 1.0) / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            // Anti-aliased disc with a dark ring, readable on light and dark taskbars.
            let alpha = (c + 0.5 - d).clamp(0.0, 1.0);
            let ring = d > c - 3.0;
            let (pr, pg, pb) = if ring { (20, 20, 24) } else { (r, g, b) };
            rgba.extend_from_slice(&[pr, pg, pb, (alpha * 255.0) as u8]);
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).ok()
}

fn build_menu(profiles: &[String], active: &str, cx: &App) -> (Menu, Items) {
    let (visible, editing, safe, streaming) = controller(cx)
        .map(|c| {
            let c = c.read(cx);
            (
                c.overlays_visible(),
                c.is_editing(),
                c.safe_mode(),
                c.config().stream.enabled,
            )
        })
        .unwrap_or((true, false, false, false));
    let menu = Menu::new();
    let overlays = CheckMenuItem::new("Show overlays", true, visible, None);
    let edit = CheckMenuItem::new("Edit layout", true, editing, None);
    let layout = MenuItem::new("Arrange widgets…", true, None);
    let stream = CheckMenuItem::new("Stream canvas", true, streaming, None);
    let submenu = Submenu::new("Profile", true);
    let mut profile_ids = Vec::new();
    for name in profiles {
        let item = CheckMenuItem::new(name, true, name.eq_ignore_ascii_case(active), None);
        profile_ids.push((item.id().clone(), name.clone()));
        let _ = submenu.append(&item);
    }
    let settings = MenuItem::new("Settings…", true, None);
    let logs = MenuItem::new("Open logs folder", true, None);
    let safe_mode = CheckMenuItem::new("Safe mode", true, safe, None);
    let quit = MenuItem::new("Quit Slipstream", true, None);
    let _ = menu.append_items(&[
        &overlays,
        &edit,
        &layout,
        &stream,
        &submenu,
        &PredefinedMenuItem::separator(),
        &settings,
        &logs,
        &safe_mode,
        &PredefinedMenuItem::separator(),
        &quit,
    ]);
    (
        menu,
        Items {
            overlays,
            edit,
            layout,
            stream,
            profiles: profile_ids,
            settings,
            logs,
            safe_mode,
            quit,
        },
    )
}

/// Creates the tray icon. Logs and returns quietly if the shell has no tray.
pub fn install(cx: &mut App) {
    let Some(controller) = controller(cx) else {
        return;
    };
    let (profiles, active) = {
        let c = controller.read(cx);
        (
            c.profiles()
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>(),
            c.config().active_profile.clone(),
        )
    };
    let (menu, items) = build_menu(&profiles, &active, cx);
    let mut builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Slipstream: Waiting for iRacing");
    if let Some(icon) = status_icon(Connection::Waiting) {
        builder = builder.with_icon(icon);
    }
    let icon = match builder.build() {
        Ok(icon) => icon,
        Err(error) => {
            tracing::warn!(%error, "no tray icon");
            return;
        }
    };
    cx.set_global(TrayState {
        icon,
        items,
        profile_names: profiles,
        active,
        connection: None,
    });
    cx.observe(&controller, |_, cx| refresh(cx)).detach();
    refresh(cx);
    cx.spawn(async move |cx: &mut AsyncApp| {
        loop {
            cx.background_executor().timer(POLL).await;
            let events: Vec<MenuEvent> = MenuEvent::receiver().try_iter().collect();
            // Drain every click, so none is left for the next poll.
            let clicks: Vec<TrayIconEvent> = TrayIconEvent::receiver().try_iter().collect();
            let opened = clicks.iter().any(|e| {
                matches!(
                    e,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                )
            });
            if events.is_empty() && !opened {
                continue;
            }
            cx.update(|cx| {
                events.into_iter().for_each(|e| handle(&e.id, cx));
                if opened {
                    crate::settings::open_layout(cx);
                }
            });
        }
    })
    .detach();
}

/// Brings the menu and icon in line with the controller.
fn refresh(cx: &mut App) {
    let Some(controller) = controller(cx) else {
        return;
    };
    let (visible, editing, safe, streaming, connection, names, active) = {
        let c = controller.read(cx);
        (
            c.overlays_visible(),
            c.is_editing(),
            c.safe_mode(),
            c.config().stream.enabled,
            c.status().connection,
            c.profiles()
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>(),
            c.config().active_profile.clone(),
        )
    };
    let rebuild = cx
        .try_global::<TrayState>()
        .is_some_and(|t| t.profile_names != names || t.active != active);
    let rebuilt = rebuild.then(|| build_menu(&names, &active, cx));
    if !cx.has_global::<TrayState>() {
        return;
    }
    let tray = cx.global_mut::<TrayState>();
    if let Some((menu, items)) = rebuilt {
        tray.icon.set_menu(Some(Box::new(menu)));
        tray.items = items;
        tray.profile_names = names;
        tray.active = active;
    }
    tray.items.overlays.set_checked(visible);
    tray.items.edit.set_checked(editing);
    tray.items.stream.set_checked(streaming);
    tray.items.safe_mode.set_checked(safe);
    if tray.connection != Some(connection) {
        tray.connection = Some(connection);
        let _ = tray.icon.set_icon(status_icon(connection));
        let _ = tray
            .icon
            .set_tooltip(Some(format!("Slipstream: {}", connection.label())));
    }
}

fn handle(id: &MenuId, cx: &mut App) {
    let Some(tray) = cx.try_global::<TrayState>() else {
        return;
    };
    let items = &tray.items;
    if id == items.overlays.id() {
        with_controller(cx, |c, cx| c.toggle_overlays(cx));
    } else if id == items.edit.id() {
        with_controller(cx, |c, cx| c.toggle_editing(cx));
    } else if id == items.layout.id() {
        crate::settings::open_layout(cx);
    } else if id == items.stream.id() {
        with_controller(cx, |c, cx| {
            let on = !c.config().stream.enabled;
            c.set_stream(on, cx);
        });
    } else if id == items.settings.id() {
        with_controller(cx, |_, cx| crate::settings::open(cx));
    } else if id == items.logs.id() {
        let dir = controller(cx).and_then(|c| c.read(cx).root().map(crate::paths::logs_dir));
        if let Some(dir) = dir {
            cx.reveal_path(&dir);
        }
    } else if id == items.safe_mode.id() {
        with_controller(cx, |c, cx| {
            let safe = !c.safe_mode();
            c.set_safe_mode(safe, cx);
        });
    } else if id == items.quit.id() {
        with_controller(cx, |c, cx| {
            c.shutdown(cx);
            cx.quit();
        });
    } else if let Some((_, name)) = items.profiles.iter().find(|(pid, _)| pid == id) {
        let name = name.clone();
        with_controller(cx, move |c, cx| c.switch_profile(&name, cx));
    }
}
