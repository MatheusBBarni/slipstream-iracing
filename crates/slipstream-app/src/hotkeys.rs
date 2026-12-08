//! Global hotkeys (PLAT-30): toggle overlays, toggle edit mode, cycle
//! profile, and one per widget. They work while the sim has focus and are
//! re-registered whenever the bindings change.

use std::collections::HashMap;
use std::time::Duration;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui_kit::{App, AsyncApp, Global};

use crate::controller::{controller, with_controller};

const POLL: Duration = Duration::from_millis(25);

#[derive(Debug, Clone, PartialEq)]
enum Action {
    ToggleOverlays,
    ToggleEdit,
    CycleProfile,
    ToggleWidget(String),
}

struct HotkeyState {
    manager: GlobalHotKeyManager,
    registered: Vec<HotKey>,
    actions: HashMap<u32, Action>,
    /// The bindings last registered, to skip identical re-registration.
    bindings: Vec<(String, Action)>,
}

impl Global for HotkeyState {}

fn bindings(cx: &App) -> Vec<(String, Action)> {
    let Some(controller) = controller(cx) else {
        return Vec::new();
    };
    let keys = &controller.read(cx).config().hotkeys;
    let mut out = vec![
        (keys.toggle_overlays.clone(), Action::ToggleOverlays),
        (keys.toggle_edit_mode.clone(), Action::ToggleEdit),
        (keys.cycle_profile.clone(), Action::CycleProfile),
    ];
    for (id, combo) in &keys.widgets {
        out.push((combo.clone(), Action::ToggleWidget(id.clone())));
    }
    out.retain(|(combo, _)| !combo.trim().is_empty());
    out
}

/// Parses a binding such as `Ctrl+Shift+O`.
pub fn parse(combo: &str) -> Result<HotKey, String> {
    combo.trim().parse::<HotKey>().map_err(|e| e.to_string())
}

/// Starts listening. Logs and returns quietly if the OS refuses.
pub fn install(cx: &mut App) {
    let manager = match GlobalHotKeyManager::new() {
        Ok(manager) => manager,
        Err(error) => {
            tracing::warn!(%error, "global hotkeys are unavailable");
            return;
        }
    };
    cx.set_global(HotkeyState {
        manager,
        registered: Vec::new(),
        actions: HashMap::new(),
        bindings: Vec::new(),
    });
    register(cx);
    if let Some(controller) = controller(cx) {
        cx.observe(&controller, |_, cx| register(cx)).detach();
    }
    cx.spawn(async move |cx: &mut AsyncApp| {
        loop {
            cx.background_executor().timer(POLL).await;
            let events: Vec<GlobalHotKeyEvent> = GlobalHotKeyEvent::receiver()
                .try_iter()
                .filter(|e| e.state == HotKeyState::Pressed)
                .collect();
            if events.is_empty() {
                continue;
            }
            cx.update(|cx| events.iter().for_each(|e| fire(e.id, cx)));
        }
    })
    .detach();
}

fn register(cx: &mut App) {
    let wanted = bindings(cx);
    let mut failures = Vec::new();
    {
        if !cx.has_global::<HotkeyState>() {
            return;
        }
        let state = cx.global_mut::<HotkeyState>();
        if state.bindings == wanted {
            return;
        }
        let _ = state.manager.unregister_all(&state.registered);
        state.registered.clear();
        state.actions.clear();
        for (combo, action) in &wanted {
            match parse(combo) {
                Ok(hotkey) => match state.manager.register(hotkey) {
                    Ok(()) => {
                        state.actions.insert(hotkey.id(), action.clone());
                        state.registered.push(hotkey);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "hotkey registration failed");
                        failures.push(format!("{combo} is already used by another app"));
                    }
                },
                Err(_) => failures.push(format!("{combo} is not a valid shortcut")),
            }
        }
        state.bindings = wanted;
    }
    if !failures.is_empty() {
        with_controller(cx, move |c, cx| {
            for failure in failures {
                c.notify_user(format!("Shortcut not set: {failure}."), cx);
            }
        });
    }
}

fn fire(id: u32, cx: &mut App) {
    let Some(action) = cx
        .try_global::<HotkeyState>()
        .and_then(|s| s.actions.get(&id).cloned())
    else {
        return;
    };
    with_controller(cx, move |c, cx| match action {
        Action::ToggleOverlays => c.toggle_overlays(cx),
        Action::ToggleEdit => c.toggle_editing(cx),
        Action::CycleProfile => c.cycle_profile(cx),
        Action::ToggleWidget(id) => c.toggle_widget(&id, cx),
    });
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn default_bindings_parse() {
        for combo in ["Ctrl+Shift+O", "Ctrl+Shift+E", "Ctrl+Shift+P", "Alt+F1"] {
            assert!(parse(combo).is_ok(), "{combo}");
        }
        assert!(parse("Ctrl+").is_err());
    }
}
