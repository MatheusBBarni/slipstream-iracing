//! The settings window (PLAT-23): General, Profiles, Theme, Hotkeys,
//! Advanced, and one page per placed widget whose fields are generated from
//! the widget's settings schema (EDIT-04). Every change applies live
//! (PLAT-22) through the controller.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::setting::{
    NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage, SettingSection,
    Settings, SettingsState,
};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, Global, IntoElement,
    ParentElement, PathPromptOptions, Render, SharedString, Styled, Task, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use slipstream_config::{
    AppConfig, FuelUnit, HexColour, Palette, SpeedUnit, StreamBackground, TemperatureUnit,
    TextTone, Theme, UpdateChannel, VisibilityMode, WidgetInstance, WidgetKind,
};
use slipstream_model::format::clock;
use slipstream_telemetry::source::{ReplayCommand, SourceKind};
use slipstream_widgets::settings::FieldKind;
use slipstream_widgets::{default_hz, normalised_settings, schema_for};

use crate::controller::{Controller, controller};
use crate::layout_map::LayoutMap;
use crate::screens::Screen;

/// The open settings window and an item to reveal in it.
#[derive(Default)]
struct SettingsWindow {
    handle: Option<AnyWindowHandle>,
    /// The window is being created: a second request must not open another.
    opening: bool,
    /// A setting item to scroll to the next time the window renders.
    reveal: Option<SharedString>,
}

impl Global for SettingsWindow {}

/// Opens the settings window, or brings it forward.
pub fn open(cx: &mut App) {
    // Deferred: callers may be inside a controller update, and the window
    // reads the controller as it opens.
    cx.defer(open_now);
}

/// Opens the settings window at a widget's page (EDIT-04).
pub fn inspect(id: String, cx: &mut App) {
    cx.default_global::<SettingsWindow>().reveal = Some(format!("inspect-{id}").into());
    open(cx);
}

/// Opens the settings window on the Layout page, to arrange widgets without
/// the sim (EDIT-01).
pub fn open_layout(cx: &mut App) {
    cx.default_global::<SettingsWindow>().reveal = Some(LAYOUT_ITEM.into());
    open(cx);
}

fn open_now(cx: &mut App) {
    let existing = cx.default_global::<SettingsWindow>().handle;
    if let Some(handle) = existing {
        let shown = cx.update_window(handle, |_, window, _| window.activate_window());
        if shown.is_ok() {
            cx.refresh_windows();
            return;
        }
    }
    let state = cx.default_global::<SettingsWindow>();
    if state.opening {
        // The window in flight shows the requested item on its first render.
        return;
    }
    state.opening = true;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(720.)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Slipstream settings".into()),
            ..TitlebarOptions::default()
        }),
        window_min_size: Some(size(px(720.), px(480.))),
        ..WindowOptions::default()
    };
    let task = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| SettingsView::new(window, cx))
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let opened = task.await;
        cx.update(|cx| {
            let state = cx.default_global::<SettingsWindow>();
            state.opening = false;
            match opened {
                Ok((handle, _)) => state.handle = Some(handle),
                Err(error) => tracing::error!(%error, "could not open the settings window"),
            }
        });
    })
    .detach();
}

/// Draft text for the forms that create things.
#[derive(Default)]
struct Drafts {
    profile_name: SharedString,
    confirm_delete: Option<String>,
    rule_session: SharedString,
    rule_car: SharedString,
    rule_class: SharedString,
    rule_profile: SharedString,
}

pub struct SettingsView {
    state: Entity<SettingsState>,
    drafts: Entity<Drafts>,
    layout_map: Entity<LayoutMap>,
    _observe: Option<gpui_kit::Subscription>,
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| SettingsState::new(window, cx));
        let drafts = cx.new(|_| Drafts::default());
        let layout_map = cx.new(LayoutMap::new);
        let observe = controller(cx).map(|c| cx.observe(&c, |_, _, cx| cx.notify()));
        // Closing the window keeps the app in the tray unless the user
        // turned that off (PLAT-32).
        window.on_window_should_close(cx, |_, cx| {
            cx.default_global::<SettingsWindow>().handle = None;
            let close_to_tray =
                controller(cx).is_none_or(|c| c.read(cx).config().general.close_to_tray);
            if !close_to_tray && let Some(c) = controller(cx) {
                c.update(cx, |c, cx| c.shutdown(cx));
                cx.quit();
            }
            true
        });
        Self {
            state,
            drafts,
            layout_map,
            _observe: observe,
        }
    }
}

// ----- Small helpers -----

fn read<T: Default>(cx: &App, f: impl FnOnce(&Controller) -> T) -> T {
    controller(cx).map(|c| f(c.read(cx))).unwrap_or_default()
}

fn update(cx: &mut App, f: impl FnOnce(&mut Controller, &mut Context<Controller>)) {
    if let Some(c) = controller(cx) {
        c.update(cx, f);
    }
}

fn set_config(cx: &mut App, f: impl FnOnce(&mut AppConfig)) {
    update(cx, |c, cx| c.update_config(cx, f));
}

/// A group with a heading. The heading is the group's first row rather than
/// the Settings component's group title: a component title also lists the
/// group under its page in the sidebar, and that entry follows the scroll
/// position, so it jumped to the last group as soon as a short page reached
/// its end. Pages are the only sidebar entries now. Like the component's
/// title, the heading hides while a search runs.
fn section(title: impl Into<SharedString>, description: Option<&'static str>) -> SettingGroup {
    let title = title.into();
    SettingGroup::new().item(SettingItem::render(move |_, _, cx| {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_1()
            .text_color(muted)
            .line_height(gpui_kit::relative(1.25))
            .child(title.clone())
            .when_some(description, |el, description| {
                el.child(div().text_sm().child(description))
            })
    }))
}

fn switch(
    title: &'static str,
    get: fn(&AppConfig) -> bool,
    set: fn(&mut AppConfig, bool),
) -> SettingItem {
    SettingItem::new(
        title,
        SettingField::switch(
            move |cx| read(cx, |c| get(c.config())),
            move |value, cx| set_config(cx, |config| set(config, value)),
        ),
    )
}

fn options(pairs: &[(&'static str, &'static str)]) -> Vec<(SharedString, SharedString)> {
    pairs
        .iter()
        .map(|(v, l)| (SharedString::from(*v), SharedString::from(*l)))
        .collect()
}

fn button(id: impl Into<gpui_kit::ElementId>, label: &'static str) -> Button {
    Button::new(id).small().outline().label(label)
}

/// How long a shortcut field waits after the last keystroke before it saves:
/// "Ctrl+S" on the way to "Ctrl+Shift+O" must never become a live hotkey.
const SHORTCUT_SETTLE: Duration = Duration::from_millis(900);

/// What is being typed into the validated text fields.
#[derive(Default)]
struct FieldDrafts(HashMap<SharedString, FieldDraft>);

impl Global for FieldDrafts {}

struct FieldDraft {
    text: SharedString,
    /// The saved value when `text` was typed. The draft shows only while the
    /// saved value is still this one, so an undo or a profile switch wins.
    base: SharedString,
    /// A save waiting for the typing to settle; dropped by the next keystroke.
    _save: Option<Task<()>>,
}

/// A text field that keeps what the user types even when it is not a valid
/// value yet. The Settings component puts the saved value back into an input
/// whenever the two differ, which would undo every keystroke of a half-typed
/// colour or shortcut. `save` stores the text if it is valid and ignores it
/// otherwise; with `settle` it runs only once typing has paused.
fn draft_input(
    key: impl Into<SharedString>,
    settle: Option<Duration>,
    saved: impl Fn(&App) -> SharedString + 'static,
    save: impl Fn(&str, &mut App) + 'static,
) -> SettingField<SharedString> {
    let key: SharedString = key.into();
    let saved = Rc::new(saved);
    let save = Rc::new(save);
    let (get_key, get_saved) = (key.clone(), saved.clone());
    SettingField::input(
        move |cx| {
            let now = get_saved(cx);
            match cx
                .try_global::<FieldDrafts>()
                .and_then(|drafts| drafts.0.get(&get_key))
            {
                Some(draft) if draft.base == now => draft.text.clone(),
                _ => now,
            }
        },
        move |text: SharedString, cx| {
            let pending = match settle {
                None => {
                    save(&text, cx);
                    None
                }
                Some(delay) => {
                    let (key, saved, save, text) =
                        (key.clone(), saved.clone(), save.clone(), text.clone());
                    Some(cx.spawn(async move |cx: &mut AsyncApp| {
                        cx.background_executor().timer(delay).await;
                        cx.update(|cx| {
                            save(&text, cx);
                            let base = saved(cx);
                            if let Some(draft) = cx.default_global::<FieldDrafts>().0.get_mut(&key)
                                && draft.text == text
                            {
                                draft.base = base;
                            }
                        });
                    }))
                }
            };
            let base = saved(cx);
            cx.default_global::<FieldDrafts>().0.insert(
                key.clone(),
                FieldDraft {
                    text,
                    base,
                    _save: pending,
                },
            );
        },
    )
}

/// Asks for a file and hands the choice to `then`.
fn pick_file(cx: &mut App, then: impl FnOnce(PathBuf, &mut App) + 'static) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Some(paths))) = receiver.await
            && let Some(path) = paths.into_iter().next()
        {
            cx.update(|cx| then(path, cx));
        }
    })
    .detach();
}

/// Asks where to save and hands the choice to `then`.
fn pick_save(cx: &mut App, name: String, then: impl FnOnce(PathBuf, &mut App) + 'static) {
    let dir = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
    let receiver = cx.prompt_for_new_path(&dir, Some(&name));
    cx.spawn(async move |cx: &mut AsyncApp| {
        if let Ok(Ok(Some(path))) = receiver.await {
            cx.update(|cx| then(path, cx));
        }
    })
    .detach();
}

// ----- Pages -----

fn general_page() -> SettingPage {
    let connection = section("Connection", None).item(SettingItem::render(|_, _, cx| {
        let theme = cx.theme().clone();
        let (status, replay_path) = read(cx, |c| {
            (
                Some(c.status().clone()),
                c.replay_path().map(|p| p.to_path_buf()),
            )
        });
        let status = status.unwrap_or_default();
        let source = match status.source {
            Some(SourceKind::Live) => "Live sim",
            Some(SourceKind::Replay) => "Replay file",
            Some(SourceKind::Mock) => "Sample data",
            None => "None",
        };
        let file = replay_path
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(status.connection.label()),
                    )
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(format!("Source: {source}{file}")),
                    ),
            )
            .when_some(status.message.clone(), |d, message| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(message),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("source-live", "Wait for iRacing").on_click(|_, _, cx| {
                            update(cx, |c, cx| c.use_live(cx));
                        }),
                    )
                    .child(
                        button("source-replay", "Open replay…").on_click(|_, _, cx| {
                            pick_file(cx, |path, cx| update(cx, |c, cx| c.open_replay(path, cx)));
                        }),
                    )
                    .child(
                        button("source-mock", "Use sample data").on_click(|_, _, cx| {
                            update(cx, |c, cx| c.use_mock(cx));
                        }),
                    ),
            )
    }));

    let replay = section(
        "Replay",
        Some("Play an .ibt telemetry file. Widgets show it as if it were live."),
    )
    .item(SettingItem::render(|_, _, cx| {
        let position = read(cx, |c| c.status().replay);
        let theme = cx.theme().clone();
        match position {
            None => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("No replay is playing.")
                .into_any_element(),
            Some(p) => h_flex()
                .gap_2()
                .child(
                    button("replay-toggle", if p.paused { "Play" } else { "Pause" }).on_click(
                        move |_, _, cx| {
                            let command = if p.paused {
                                ReplayCommand::Play
                            } else {
                                ReplayCommand::Pause
                            };
                            read(cx, |c| {
                                c.replay(command);
                            });
                        },
                    ),
                )
                .child(
                    button("replay-back", "Back 30 s").on_click(move |_, _, cx| {
                        let at = ((p.current_s - 30.0) / p.duration_s.max(1.0)).clamp(0.0, 1.0);
                        read(cx, |c| c.replay(ReplayCommand::Seek(at)));
                    }),
                )
                .child(
                    button("replay-forward", "Forward 30 s").on_click(move |_, _, cx| {
                        let at = ((p.current_s + 30.0) / p.duration_s.max(1.0)).clamp(0.0, 1.0);
                        read(cx, |c| c.replay(ReplayCommand::Seek(at)));
                    }),
                )
                .child(
                    div()
                        .font_features(slipstream_widgets::parts::tabular())
                        .child(format!(
                            "{} / {}  at {}x",
                            clock(Some(p.current_s)),
                            clock(Some(p.duration_s)),
                            p.speed
                        )),
                )
                .into_any_element(),
        }
    }))
    .item(SettingItem::new(
        "Speed",
        SettingField::dropdown(
            options(&[
                ("0.5", "0.5x"),
                ("1", "1x"),
                ("2", "2x"),
                ("4", "4x"),
                ("8", "8x"),
            ]),
            |cx| {
                let speed = read(cx, |c| c.status().replay.map(|p| p.speed).unwrap_or(1.0));
                SharedString::from(format!("{speed}"))
            },
            |value, cx| {
                if let Ok(speed) = value.parse::<f64>() {
                    read(cx, |c| c.replay(ReplayCommand::Speed(speed)));
                }
            },
        ),
    ));

    let startup = section("Startup", None)
        .item(switch(
            "Start with Windows",
            |c| c.general.autostart,
            |c, v| c.general.autostart = v,
        ))
        .item(switch(
            "Start minimised to the tray",
            |c| c.general.start_minimised,
            |c, v| c.general.start_minimised = v,
        ))
        .item(switch(
            "Closing this window keeps Slipstream in the tray",
            |c| c.general.close_to_tray,
            |c, v| c.general.close_to_tray = v,
        ));

    let overlays = section("Overlays", None)
        .item(switch(
            "Hide overlays in the garage",
            |c| c.general.hide_in_garage,
            |c, v| c.general.hide_in_garage = v,
        ))
        .item(
            SettingItem::new(
                "Safe mode",
                SettingField::switch(
                    |cx| read(cx, Controller::safe_mode),
                    |value, cx| update(cx, |c, cx| c.set_safe_mode(value, cx)),
                ),
            )
            .description("Turns every widget off and uses the default theme, so you can recover from a broken layout."),
        );

    let updates = section("Updates", None)
        .item(
            switch(
                "Check for updates",
                |c| c.general.update_check,
                |c, v| c.general.update_check = v,
            )
            .description(
                "The only network request Slipstream makes by default. It downloads new \
                 versions and installs them the next time Slipstream starts, never during \
                 a session.",
            ),
        )
        .item(
            SettingItem::new(
                "Channel",
                SettingField::dropdown(
                    options(&[("stable", "Stable"), ("beta", "Beta")]),
                    |cx| {
                        SharedString::from(
                            read(cx, |c| Some(c.config().general.update_channel))
                                .unwrap_or_default()
                                .as_str(),
                        )
                    },
                    |value, cx| {
                        let channel = match value.as_ref() {
                            "beta" => UpdateChannel::Beta,
                            _ => UpdateChannel::Stable,
                        };
                        set_config(cx, |c| c.general.update_channel = channel);
                    },
                ),
            )
            .description(
                "Beta gets new versions first, for testing. After switching back to \
                 Stable, you move to the next Stable release newer than your version.",
            ),
        )
        .item(SettingItem::render(|_, _, cx| {
            let (label, can_check) = read(cx, |c| {
                let state = c.update_state();
                (
                    state.label(),
                    state.can_check() && c.config().general.update_check,
                )
            });
            h_flex()
                .gap_3()
                .justify_between()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(
                    button("check-updates", "Check now")
                        .disabled(!can_check)
                        .on_click(|_, _, cx| update(cx, |c, cx| c.check_updates_now(cx))),
                )
        }));

    let privacy = section("Privacy", None).item(
        switch(
            "Allow sending crash reports",
            |c| c.general.crash_reports,
            |c, v| c.general.crash_reports = v,
        )
        .description(
            "Off by default. Reports are saved on this PC either way; you review them in \
             Advanced and choose to send them. They hold no driver names or iRacing IDs.",
        ),
    );

    SettingPage::new("General")
        .resettable(false)
        .group(notices_group())
        .groups([connection, replay, startup, overlays, updates, privacy])
}

/// Streaming (STR-01, STR-02) and the VR capture note (VR-01).
fn streaming_page(cx: &App) -> SettingPage {
    let mut profiles: Vec<(SharedString, SharedString)> =
        vec![("".into(), "Same as the driver's screen".into())];
    profiles.extend(read(cx, |c| {
        c.profiles()
            .iter()
            .map(|p| {
                (
                    SharedString::from(p.name.clone()),
                    SharedString::from(p.name.clone()),
                )
            })
            .collect::<Vec<_>>()
    }));

    let canvas = section(
        "Stream canvas",
        Some(
            "A 1920×1080 window for OBS Window Capture. It is a normal window: it can sit \
             on another monitor or behind other windows, and it never covers the sim.",
        ),
    )
    .item(
        SettingItem::new(
            "Show the stream canvas",
            SettingField::switch(
                |cx| read(cx, |c| c.config().stream.enabled),
                |value, cx| update(cx, |c, cx| c.set_stream(value, cx)),
            ),
        )
        .id("stream-enabled"),
    )
    .item(
        SettingItem::new(
            "Profile",
            SettingField::dropdown(
                profiles,
                |cx| {
                    SharedString::from(
                        read(cx, |c| c.config().stream.profile.clone()).unwrap_or_default(),
                    )
                },
                |value, cx| {
                    let name = (!value.is_empty()).then(|| value.to_string());
                    set_config(cx, |c| c.stream.profile = name);
                },
            ),
        )
        .description(
            "The stream can show a different layout from yours, for example Broadcast \
                 on stream while you drive with Minimal.",
        ),
    )
    .item(
        SettingItem::new(
            "Background",
            SettingField::dropdown(
                options(&[
                    ("chroma_key", "Chroma key colour"),
                    ("transparent", "Transparent"),
                ]),
                |cx| {
                    let background = read(cx, |c| c.config().stream.background);
                    SharedString::from(match background {
                        StreamBackground::ChromaKey => "chroma_key",
                        StreamBackground::Transparent => "transparent",
                    })
                },
                |value, cx| {
                    let background = match value.as_ref() {
                        "transparent" => StreamBackground::Transparent,
                        _ => StreamBackground::ChromaKey,
                    };
                    set_config(cx, |c| c.stream.background = background);
                },
            ),
        )
        .description(
            "Chroma key works with every GPU driver: add a Chroma Key filter in OBS. \
                 Transparent needs OBS to capture per-pixel alpha, which some drivers drop.",
        ),
    )
    .item(
        SettingItem::new(
            "Chroma key colour",
            draft_input(
                "stream-chroma",
                None,
                |cx| {
                    SharedString::from(
                        read(cx, |c| Some(c.config().stream.chroma))
                            .map(|h| h.to_string())
                            .unwrap_or_default(),
                    )
                },
                |v, cx| {
                    // Partial input is not saved until it is a valid #RRGGBB.
                    if let Ok(hex) = v.trim().parse::<HexColour>() {
                        set_config(cx, |c| c.stream.chroma = hex);
                    }
                },
            ),
        )
        .description(
            "Hex colour. Pick one no widget uses; the default is broadcast green #00B140.",
        ),
    );

    let vr = section("VR", None).item(SettingItem::render(|_, _, cx| {
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(
                "In VR, add Slipstream to OpenKneeboard as a Window Capture tab: capture the \
                 stream canvas, or one overlay window per monitor. The README's Streaming and \
                 VR guide has the steps.",
            )
    }));

    SettingPage::new("Streaming")
        .resettable(false)
        .groups([canvas, vr])
}

fn notices_group() -> SettingGroup {
    SettingGroup::new().item(SettingItem::render(|_, _, cx| {
        let notices = read(cx, |c| c.notices().to_vec());
        let theme = cx.theme().clone();
        let mut list = v_flex().gap_2();
        if notices.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("No messages."),
            );
        }
        for (ix, notice) in notices.into_iter().enumerate() {
            list = list.child(
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(div().flex_1().min_w_0().text_sm().child(notice))
                    .child(
                        Button::new(("dismiss-notice", ix))
                            .small()
                            .ghost()
                            .label("Dismiss")
                            .on_click(move |_, _, cx| update(cx, |c, cx| c.dismiss_notice(ix, cx))),
                    ),
            );
        }
        list
    }))
}

fn profiles_page(drafts: &Entity<Drafts>) -> SettingPage {
    let names_for_dropdown = |cx: &App| {
        read(cx, |c| {
            c.profiles()
                .iter()
                .map(|p| {
                    (
                        SharedString::from(p.name.clone()),
                        SharedString::from(p.name.clone()),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    let active = section("Active profile", None).item(SettingItem::render(move |_, _, cx| {
        let names = names_for_dropdown(cx);
        let active = read(cx, |c| c.config().active_profile.clone());
        let mut row = h_flex().gap_2().flex_wrap();
        for (ix, (name, _)) in names.into_iter().enumerate() {
            let selected = name.as_ref().eq_ignore_ascii_case(&active);
            let target = name.to_string();
            row = row.child(
                Button::new(("profile", ix))
                    .small()
                    .when_selected(selected)
                    .label(name)
                    .on_click(move |_, _, cx| {
                        let target = target.clone();
                        update(cx, move |c, cx| c.switch_profile(&target, cx));
                    }),
            );
        }
        row
    }));

    let d = drafts.clone();
    let d2 = drafts.clone();
    let manage = section("Manage", None)
        .item(SettingItem::new(
            "Name",
            SettingField::input(
                move |cx| d.read(cx).profile_name.clone(),
                move |value, cx| d2.update(cx, |d, _| d.profile_name = value),
            ),
        ))
        .item({
            let drafts = drafts.clone();
            SettingItem::render(move |_, _, cx| {
                let name = drafts.read(cx).profile_name.to_string();
                let active = read(cx, |c| c.config().active_profile.clone());
                let confirm = drafts.read(cx).confirm_delete.clone();
                let (n1, n2, n3) = (name.clone(), name.clone(), name.clone());
                let (dr1, dr2, dr3) = (drafts.clone(), drafts.clone(), drafts.clone());
                let theme = cx.theme().clone();
                let mut col = v_flex().gap_2().child(
                    h_flex()
                        .gap_2()
                        .child(
                            button("profile-new", "Create empty").on_click(move |_, _, cx| {
                                let n = n1.clone();
                                update(cx, move |c, cx| c.create_profile(&n, false, cx));
                            }),
                        )
                        .child(button("profile-clone", "Duplicate active").on_click(
                            move |_, _, cx| {
                                let n = n2.clone();
                                update(cx, move |c, cx| c.create_profile(&n, true, cx));
                            },
                        ))
                        .child(button("profile-rename", "Rename active").on_click(
                            move |_, _, cx| {
                                let n = n3.clone();
                                update(cx, move |c, cx| c.rename_active(&n, cx));
                            },
                        ))
                        .child({
                            let active = active.clone();
                            Button::new("profile-delete")
                                .small()
                                .outline()
                                .danger()
                                .label("Delete active…")
                                .on_click(move |_, _, cx| {
                                    let active = active.clone();
                                    dr1.update(cx, |d, cx| {
                                        d.confirm_delete = Some(active);
                                        cx.notify();
                                    });
                                })
                        }),
                );
                if let Some(target) = confirm {
                    let t = target.clone();
                    col =
                        col.child(
                            h_flex()
                                .gap_2()
                                .p_2()
                                .rounded(theme.radius)
                                .border_1()
                                .border_color(theme.danger)
                                .child(div().flex_1().child(format!(
                                    "Delete \"{target}\"? This removes its layout."
                                )))
                                .child(
                                    Button::new("profile-delete-confirm")
                                        .small()
                                        .danger()
                                        .label("Delete")
                                        .on_click(move |_, _, cx| {
                                            let t = t.clone();
                                            dr2.update(cx, |d, cx| {
                                                d.confirm_delete = None;
                                                cx.notify();
                                            });
                                            update(cx, move |c, cx| c.delete_profile(&t, cx));
                                        }),
                                )
                                .child(
                                    Button::new("profile-delete-cancel")
                                        .small()
                                        .ghost()
                                        .label("Cancel")
                                        .on_click(move |_, _, cx| {
                                            dr3.update(cx, |d, cx| {
                                                d.confirm_delete = None;
                                                cx.notify();
                                            });
                                        }),
                                ),
                        );
                }
                col
            })
        });

    let share = section(
        "Share",
        Some("A layout file (.slip.toml) holds the widgets, DDU pages and theme."),
    )
    .item(SettingItem::render(|_, _, cx| {
        let name = read(cx, |c| {
            c.active().map(|p| p.name.clone()).unwrap_or_default()
        });
        let (a, b) = (name.clone(), name);
        h_flex()
            .gap_2()
            .child(button("import", "Import…").on_click(|_, _, cx| {
                pick_file(cx, |path, cx| update(cx, |c, cx| c.import(&path, cx)));
            }))
            .child(
                button("export-profile", "Export profile…").on_click(move |_, _, cx| {
                    pick_save(cx, format!("{a}.toml"), |path, cx| {
                        update(cx, |c, cx| c.export(&path, false, cx));
                    });
                }),
            )
            .child(
                button("export-layout", "Export shareable layout…").on_click(move |_, _, cx| {
                    pick_save(
                        cx,
                        format!("{b}.{}", slipstream_config::LAYOUT_EXTENSION),
                        |path, cx| update(cx, |c, cx| c.export(&path, true, cx)),
                    );
                }),
            )
    }));

    SettingPage::new("Profiles").resettable(false).groups([
        active,
        manage,
        share,
        auto_switch_group(drafts),
    ])
}

const SESSIONS: &[(&str, &str)] = &[
    ("", "Any session"),
    ("race", "Race"),
    ("lone_qualify", "Lone qualify"),
    ("open_qualify", "Open qualify"),
    ("practice", "Practice"),
    ("offline_testing", "Offline testing"),
];

fn auto_switch_group(drafts: &Entity<Drafts>) -> SettingGroup {
    let text = |get: fn(&Drafts) -> SharedString,
                set: fn(&mut Drafts, SharedString),
                drafts: &Entity<Drafts>| {
        let (a, b) = (drafts.clone(), drafts.clone());
        SettingField::input(
            move |cx| get(a.read(cx)),
            move |v, cx| b.update(cx, |d, _| set(d, v)),
        )
    };
    let (s1, s2) = (drafts.clone(), drafts.clone());
    let (p1, p2) = (drafts.clone(), drafts.clone());
    let rules_drafts = drafts.clone();
    section("Auto-switch", Some("When a session starts, Slipstream picks a profile by session type, car or class. The most specific rule wins."))
        .item(SettingItem::render(|_, _, cx| {
            let rules = read(cx, |c| c.config().auto_switch.clone());
            let theme = cx.theme().clone();
            let mut list = v_flex().gap_1();
            if rules.is_empty() {
                list = list.child(div().text_sm().text_color(theme.muted_foreground).child("No rules."));
            }
            for (ix, rule) in rules.iter().enumerate() {
                let mut parts = Vec::new();
                if let Some(s) = rule.session_type {
                    let key = toml::Value::try_from(s).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
                    let label = SESSIONS.iter().find(|(k, _)| *k == key).map_or("?", |(_, l)| *l);
                    parts.push(label.to_owned());
                }
                if let Some(car) = &rule.car_path {
                    parts.push(format!("car {car}"));
                }
                if let Some(class) = &rule.car_class {
                    parts.push(format!("class {class}"));
                }
                if parts.is_empty() {
                    parts.push("Any session".to_owned());
                }
                list = list.child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().text_sm().child(format!("{} → {}", parts.join(" + "), rule.profile)))
                        .child(
                            Button::new(("rule-remove", ix))
                                .small()
                                .ghost()
                                .label("Remove")
                                .on_click(move |_, _, cx| {
                                    set_config(cx, move |c| {
                                        if ix < c.auto_switch.len() {
                                            c.auto_switch.remove(ix);
                                        }
                                    });
                                }),
                        ),
                );
            }
            list
        }))
        .item(SettingItem::new(
            "Session",
            SettingField::dropdown(
                options(SESSIONS),
                move |cx| s1.read(cx).rule_session.clone(),
                move |v, cx| s2.update(cx, |d, _| d.rule_session = v),
            ),
        ))
        .item(SettingItem::new(
            "Car (CarPath, optional)",
            text(|d| d.rule_car.clone(), |d, v| d.rule_car = v, drafts),
        ))
        .item(SettingItem::new(
            "Car class (optional)",
            text(|d| d.rule_class.clone(), |d, v| d.rule_class = v, drafts),
        ))
        .item(SettingItem::new(
            "Profile",
            SettingField::render(move |_, _, cx| {
                let names: Vec<String> = read(cx, |c| c.profiles().iter().map(|p| p.name.clone()).collect());
                let chosen = p1.read(cx).rule_profile.clone();
                let mut row = h_flex().gap_1().flex_wrap();
                for (ix, name) in names.into_iter().enumerate() {
                    let p = p2.clone();
                    let value: SharedString = name.clone().into();
                    row = row.child(
                        Button::new(("rule-profile", ix))
                            .small()
                            .when_selected(chosen == value)
                            .label(name)
                            .on_click(move |_, _, cx| {
                                let value = value.clone();
                                p.update(cx, |d, cx| {
                                    d.rule_profile = value;
                                    cx.notify();
                                });
                            }),
                    );
                }
                row
            }),
        ))
        .item(SettingItem::render(move |_, _, _| {
            let drafts = rules_drafts.clone();
            button("rule-add", "Add rule").on_click(move |_, _, cx| {
                let d = drafts.read(cx);
                if d.rule_profile.is_empty() {
                    update(cx, |c, cx| c.notify_user("Choose the profile the rule switches to.", cx));
                    return;
                }
                let session = toml::Value::String(d.rule_session.to_string())
                    .try_into::<slipstream_config::SessionKind>()
                    .ok();
                let mut rule = slipstream_config::AutoSwitchRule::new(d.rule_profile.to_string());
                rule.session_type = session;
                rule.car_path = Some(d.rule_car.trim().to_owned()).filter(|s| !s.is_empty());
                rule.car_class = Some(d.rule_class.trim().to_owned()).filter(|s| !s.is_empty());
                set_config(cx, move |c| c.auto_switch.push(rule));
            })
        }))
}

/// Reads the theme being edited: the profile's override if it has one.
fn edited_theme(c: &Controller) -> Theme {
    c.active()
        .and_then(|p| p.theme_override)
        .unwrap_or(c.config().theme)
}

fn set_theme(cx: &mut App, f: impl FnOnce(&mut Theme)) {
    update(cx, |c, cx| {
        let has_override = c.active().is_some_and(|p| p.theme_override.is_some());
        let mut theme = edited_theme(c);
        f(&mut theme);
        if has_override {
            c.set_theme_override(Some(theme.normalised()), cx);
        } else {
            c.update_config(cx, |config| config.theme = theme);
        }
    });
}

fn number(
    title: &'static str,
    (min, max, step): (f64, f64, f64),
    get: fn(&Theme) -> f64,
    set: fn(&mut Theme, f64),
) -> SettingItem {
    SettingItem::new(
        title,
        SettingField::number_input(
            NumberFieldOptions { min, max, step },
            move |cx| read(cx, |c| get(&edited_theme(c))),
            move |v, cx| set_theme(cx, |t| set(t, v)),
        ),
    )
}

fn colour(
    title: &'static str,
    get: fn(&Theme) -> HexColour,
    set: fn(&mut Theme, HexColour),
) -> SettingItem {
    SettingItem::new(
        title,
        draft_input(
            format!("theme-colour-{title}"),
            None,
            move |cx| {
                SharedString::from(
                    read(cx, |c| Some(get(&edited_theme(c))))
                        .map(|h| h.to_string())
                        .unwrap_or_default(),
                )
            },
            move |v, cx| {
                // Partial input is not saved until it is a valid #RRGGBB.
                if let Ok(hex) = v.trim().parse::<HexColour>() {
                    set_theme(cx, |t| set(t, hex));
                }
            },
        ),
    )
    .description("Hex colour, for example #3DA5FF.")
}

fn theme_page() -> SettingPage {
    let scope = SettingGroup::new().item(
        SettingItem::new(
            "Use a theme for this profile only",
            SettingField::switch(
                |cx| {
                    read(cx, |c| {
                        c.active().is_some_and(|p| p.theme_override.is_some())
                    })
                },
                |on, cx| {
                    update(cx, |c, cx| {
                        let theme = on.then(|| c.config().theme);
                        c.set_theme_override(theme, cx);
                    });
                },
            ),
        )
        .description("Off: the theme below applies to every profile."),
    );
    let look = section("Look", None)
        .item(number(
            "Font scale",
            (0.75, 2.0, 0.05),
            |t| t.font_scale,
            |t, v| t.font_scale = v,
        ))
        .item(number(
            "Background opacity",
            (0.0, 1.0, 0.05),
            |t| t.background_opacity,
            |t, v| t.background_opacity = v,
        ))
        .item(number(
            "Corner radius",
            (0.0, 32.0, 1.0),
            |t| t.corner_radius,
            |t, v| t.corner_radius = v,
        ))
        .item(colour("Accent", |t| t.accent, |t, c| t.accent = c))
        .item(colour(
            "Your car",
            |t| t.player_highlight,
            |t, c| t.player_highlight = c,
        ))
        .item(colour(
            "Friends",
            |t| t.friend_highlight,
            |t, c| t.friend_highlight = c,
        ))
        .item(SettingItem::new(
            "Text",
            SettingField::dropdown(
                options(&[("light", "Light text"), ("dark", "Dark text")]),
                |cx| {
                    read(cx, |c| {
                        SharedString::from(match edited_theme(c).text {
                            TextTone::Light => "light",
                            TextTone::Dark => "dark",
                        })
                    })
                },
                |v, cx| {
                    let tone = if v.as_ref() == "dark" {
                        TextTone::Dark
                    } else {
                        TextTone::Light
                    };
                    set_theme(cx, |t| t.text = tone);
                },
            ),
        ))
        .item(SettingItem::new(
            "Colour vision",
            SettingField::dropdown(
                options(&[
                    ("standard", "Standard"),
                    ("deuteranopia", "Deuteranopia"),
                    ("protanopia", "Protanopia"),
                    ("tritanopia", "Tritanopia"),
                ]),
                |cx| {
                    read(cx, |c| {
                        SharedString::from(match edited_theme(c).palette {
                            Palette::Standard => "standard",
                            Palette::Deuteranopia => "deuteranopia",
                            Palette::Protanopia => "protanopia",
                            Palette::Tritanopia => "tritanopia",
                        })
                    })
                },
                |v, cx| {
                    let palette = match v.as_ref() {
                        "deuteranopia" => Palette::Deuteranopia,
                        "protanopia" => Palette::Protanopia,
                        "tritanopia" => Palette::Tritanopia,
                        _ => Palette::Standard,
                    };
                    set_theme(cx, |t| t.palette = palette);
                },
            ),
        ));
    let units = section("Units", None)
        .item(SettingItem::new(
            "Speed",
            SettingField::dropdown(
                options(&[("kph", "km/h"), ("mph", "mph")]),
                |cx| {
                    read(cx, |c| {
                        SharedString::from(if c.config().units.speed == SpeedUnit::Mph {
                            "mph"
                        } else {
                            "kph"
                        })
                    })
                },
                |v, cx| {
                    let unit = if v.as_ref() == "mph" {
                        SpeedUnit::Mph
                    } else {
                        SpeedUnit::Kph
                    };
                    set_config(cx, |c| c.units.speed = unit);
                },
            ),
        ))
        .item(SettingItem::new(
            "Fuel",
            SettingField::dropdown(
                options(&[("litres", "Litres"), ("gallons", "US gallons")]),
                |cx| {
                    read(cx, |c| {
                        SharedString::from(if c.config().units.fuel == FuelUnit::Gallons {
                            "gallons"
                        } else {
                            "litres"
                        })
                    })
                },
                |v, cx| {
                    let unit = if v.as_ref() == "gallons" {
                        FuelUnit::Gallons
                    } else {
                        FuelUnit::Litres
                    };
                    set_config(cx, |c| c.units.fuel = unit);
                },
            ),
        ))
        .item(SettingItem::new(
            "Temperature",
            SettingField::dropdown(
                options(&[("celsius", "°C"), ("fahrenheit", "°F")]),
                |cx| {
                    read(cx, |c| {
                        SharedString::from(
                            if c.config().units.temperature == TemperatureUnit::Fahrenheit {
                                "fahrenheit"
                            } else {
                                "celsius"
                            },
                        )
                    })
                },
                |v, cx| {
                    let unit = if v.as_ref() == "fahrenheit" {
                        TemperatureUnit::Fahrenheit
                    } else {
                        TemperatureUnit::Celsius
                    };
                    set_config(cx, |c| c.units.temperature = unit);
                },
            ),
        ));
    let friends = section("Friends", None).item(
        SettingItem::new(
            "Customer IDs",
            draft_input(
                "friends",
                None,
                |cx| read(cx, |c| SharedString::from(c.config().friends.join(", "))),
                |v, cx| {
                    let ids: Vec<String> = v
                        .split([',', ' ', ';'])
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
                        .map(str::to_owned)
                        .collect();
                    set_config(cx, |c| c.friends = ids);
                },
            ),
        )
        .description("Highlighted in Standings and Relative. Stored only on this PC."),
    );
    SettingPage::new("Theme")
        .resettable(false)
        .groups([scope, look, units, friends])
}

fn hotkey(
    title: &'static str,
    get: fn(&AppConfig) -> String,
    set: fn(&mut AppConfig, String),
) -> SettingItem {
    SettingItem::new(
        title,
        draft_input(
            format!("hotkey-{title}"),
            Some(SHORTCUT_SETTLE),
            move |cx| SharedString::from(read(cx, |c| get(c.config()))),
            move |v, cx| {
                let combo = v.trim().to_owned();
                if combo.is_empty() || crate::hotkeys::parse(&combo).is_ok() {
                    set_config(cx, |c| set(c, combo));
                }
            },
        ),
    )
}

fn hotkeys_page() -> SettingPage {
    let global = section("Shortcuts", Some("Shortcuts work while iRacing has focus. Write them like Ctrl+Shift+O, or leave one empty to turn it off."))
        .item(hotkey(
            "Show or hide overlays",
            |c| c.hotkeys.toggle_overlays.clone(),
            |c, v| c.hotkeys.toggle_overlays = v,
        ))
        .item(hotkey(
            "Edit layout",
            |c| c.hotkeys.toggle_edit_mode.clone(),
            |c, v| c.hotkeys.toggle_edit_mode = v,
        ))
        .item(hotkey(
            "Next profile",
            |c| c.hotkeys.cycle_profile.clone(),
            |c, v| c.hotkeys.cycle_profile = v,
        ));
    let widgets = section(
        "Widgets",
        Some("Show or hide one widget of the active profile."),
    )
    .item(SettingItem::render(|_, _, cx| {
        let widgets: Vec<(String, String)> = read(cx, |c| {
            c.active()
                .map(|p| {
                    p.widgets
                        .iter()
                        .map(|w| (w.id.clone(), w.kind.display_name().to_owned()))
                        .collect()
                })
                .unwrap_or_default()
        });
        let theme = cx.theme().clone();
        let mut list = v_flex().gap_1();
        for (id, name) in widgets {
            let combo =
                read(cx, |c| c.config().hotkeys.widgets.get(&id).cloned()).unwrap_or_default();
            list = list.child(
                h_flex().gap_2().child(div().w(px(220.)).child(name)).child(
                    div()
                        .text_color(theme.muted_foreground)
                        .child(if combo.is_empty() {
                            "Not set".to_owned()
                        } else {
                            combo
                        }),
                ),
            );
        }
        list.child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("Set a widget's shortcut on its page under Widgets."),
        )
    }));
    SettingPage::new("Shortcuts")
        .resettable(false)
        .groups([global, widgets])
}

fn advanced_page() -> SettingPage {
    let files = section("Files", None).item(SettingItem::render(|_, _, cx| {
        let root = read(cx, |c| c.root().map(|p| p.to_path_buf()));
        let (r1, r2) = (root.clone(), root);
        h_flex()
            .gap_2()
            .child(
                button("open-config", "Open settings folder").on_click(move |_, _, cx| {
                    if let Some(root) = &r1 {
                        cx.reveal_path(root);
                    }
                }),
            )
            .child(
                button("open-logs", "Open logs folder").on_click(move |_, _, cx| {
                    if let Some(root) = &r2 {
                        cx.reveal_path(&crate::paths::logs_dir(root));
                    }
                }),
            )
    }));
    let about = section("About", None).item(SettingItem::render(|_, _, cx| {
        let theme = cx.theme().clone();
        v_flex()
            .gap_1()
            .text_sm()
            .child(format!(
                "Slipstream {} for iRacing",
                env!("CARGO_PKG_VERSION")
            ))
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("Not affiliated with or endorsed by iRacing.com."),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("Widget behaviour follows the specifications of irDashies (MIT)."),
            )
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("Read-only: Slipstream never writes to the sim or its files."),
            )
    }));
    SettingPage::new("Advanced").resettable(false).groups([
        files,
        whats_new_group(),
        crash_group(),
        about,
    ])
}

/// Release notes of this version (PKG-09).
fn whats_new_group() -> SettingGroup {
    section(format!("What's new in {}", crate::updates::VERSION), None).item(SettingItem::render(
        |_, _, cx| {
            let notes = crate::updates::release_notes(crate::updates::VERSION)
                .unwrap_or_else(|| "No release notes for this version.".to_owned());
            v_flex().gap_1().text_sm().children(
                notes
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .map(|line| {
                        let theme = cx.theme();
                        match line.strip_prefix("### ") {
                            Some(heading) => div()
                                .pt_2()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(heading.to_owned()),
                            None => div()
                                .text_color(theme.muted_foreground)
                                .child(line.trim_start_matches("- ").to_owned()),
                        }
                    })
                    .collect::<Vec<_>>(),
            )
        },
    ))
}

/// Saved crash reports: review, send (opt-in) or delete (PKG-07).
fn crash_group() -> SettingGroup {
    section(
        "Crash reports",
        Some(
            "Saved when Slipstream crashes. A .txt report holds the version, the error and \
             the last log lines. A .dmp file holds the program's call stacks, which can \
             include bits of text it was drawing. Open the folder to read them first.",
        ),
    )
    .item(SettingItem::render(|_, _, cx| {
        let (reports, root, allowed, sending) = read(cx, |c| {
            (
                c.crash_reports(),
                c.root().map(Path::to_path_buf),
                c.config().general.crash_reports,
                c.crash_sending(),
            )
        });
        let theme = cx.theme().clone();
        let summary = if reports.is_empty() {
            "No crash reports.".to_owned()
        } else {
            let bytes: u64 = reports.iter().map(|r| r.bytes).sum();
            format!("{} file(s), {} KB.", reports.len(), bytes.div_ceil(1024))
        };
        let send_note = if !crate::crash::can_send() {
            Some("This build cannot send reports. Attach the files to a bug report instead.")
        } else if !allowed {
            Some("Turn on \"Allow sending crash reports\" in General to send them.")
        } else {
            None
        };
        let empty = reports.is_empty();
        v_flex()
            .gap_2()
            .child(div().text_sm().child(summary))
            .children(
                reports
                    .iter()
                    .filter_map(|r| r.path.file_name())
                    .map(|name| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(name.to_string_lossy().into_owned())
                    })
                    .collect::<Vec<_>>(),
            )
            .when_some(send_note, |el, note| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(note),
                )
            })
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("crash-open", "Open folder").on_click(move |_, _, cx| {
                            if let Some(root) = &root {
                                let dir = crate::paths::crashes_dir(root);
                                let _ = std::fs::create_dir_all(&dir);
                                cx.reveal_path(&dir);
                            }
                        }),
                    )
                    .child(
                        button("crash-send", if sending { "Sending…" } else { "Send" })
                            .disabled(empty || sending || send_note.is_some())
                            .on_click(|_, _, cx| {
                                update(cx, |c, cx| c.send_crash_reports(cx));
                            }),
                    )
                    .child(
                        Button::new("crash-delete")
                            .small()
                            .ghost()
                            .label("Delete all")
                            .disabled(empty || sending)
                            .on_click(|_, _, cx| {
                                update(cx, |c, cx| c.delete_crash_reports(cx));
                            }),
                    ),
            )
    }))
}

// ----- Widget pages (EDIT-04) -----

fn widget<T: Default>(cx: &App, id: &str, f: impl FnOnce(&WidgetInstance) -> T) -> T {
    read(cx, |c| {
        c.active()
            .and_then(|p| p.widget(id))
            .map(f)
            .unwrap_or_default()
    })
}

fn edit(cx: &mut App, id: &str, f: impl FnOnce(&mut WidgetInstance)) {
    update(cx, |c, cx| c.edit_widget(id, cx, f));
}

/// Reads one schema key of a widget's settings.
fn setting(cx: &App, id: &str, key: &str) -> Option<toml::Value> {
    widget(cx, id, |w| {
        normalised_settings(w.kind, &w.settings).get(key).cloned()
    })
}

fn set_setting(cx: &mut App, id: &str, key: &'static str, value: toml::Value) {
    edit(cx, id, |w| {
        let mut table = normalised_settings(w.kind, &w.settings);
        table.insert(key.to_owned(), value);
        w.settings = normalised_settings(w.kind, &table);
    });
}

fn visibility_item(id: &str) -> SettingItem {
    let (a, b) = (id.to_owned(), id.to_owned());
    SettingItem::new(
        "Show",
        SettingField::dropdown(
            options(&[
                ("always", "Always"),
                ("on_track", "On track"),
                ("in_garage", "In the garage"),
                ("never", "Never"),
            ]),
            move |cx| {
                SharedString::from(widget(cx, &a, |w| {
                    match w.visibility.mode {
                        VisibilityMode::Always => "always",
                        VisibilityMode::OnTrack => "on_track",
                        VisibilityMode::InGarage => "in_garage",
                        VisibilityMode::Never => "never",
                    }
                    .to_owned()
                }))
            },
            move |v, cx| {
                let mode = match v.as_ref() {
                    "always" => VisibilityMode::Always,
                    "in_garage" => VisibilityMode::InGarage,
                    "never" => VisibilityMode::Never,
                    _ => VisibilityMode::OnTrack,
                };
                edit(cx, &b, |w| w.visibility.mode = mode);
            },
        ),
    )
}

fn session_toggle(
    id: &str,
    title: &'static str,
    field: fn(&mut slipstream_config::Visibility) -> &mut bool,
) -> SettingItem {
    let (a, b) = (id.to_owned(), id.to_owned());
    SettingItem::new(
        title,
        SettingField::switch(
            move |cx| widget(cx, &a, |w| *field(&mut w.visibility.clone())),
            move |v, cx| edit(cx, &b, |w| *field(&mut w.visibility) = v),
        ),
    )
}

fn schema_item(id: &str, field: &'static slipstream_widgets::SettingField) -> SettingItem {
    let key = field.key;
    let (a, b) = (id.to_owned(), id.to_owned());
    let item = match field.kind {
        FieldKind::Toggle => SettingItem::new(
            field.label,
            SettingField::switch(
                move |cx| {
                    setting(cx, &a, key)
                        .and_then(|v| v.as_bool())
                        .unwrap_or_default()
                },
                move |v, cx| set_setting(cx, &b, key, toml::Value::Boolean(v)),
            ),
        ),
        FieldKind::Integer { min, max, step } => SettingItem::new(
            field.label,
            SettingField::number_input(
                NumberFieldOptions {
                    min: min as f64,
                    max: max as f64,
                    step: step as f64,
                },
                move |cx| {
                    setting(cx, &a, key)
                        .and_then(|v| v.as_integer())
                        .unwrap_or_default() as f64
                },
                move |v, cx| set_setting(cx, &b, key, toml::Value::Integer(v.round() as i64)),
            ),
        ),
        FieldKind::Number { min, max, step } => SettingItem::new(
            field.label,
            SettingField::number_input(
                NumberFieldOptions { min, max, step },
                move |cx| {
                    setting(cx, &a, key)
                        .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
                        .unwrap_or_default()
                },
                move |v, cx| set_setting(cx, &b, key, toml::Value::Float(v)),
            ),
        ),
        FieldKind::Choice(choices) => SettingItem::new(
            field.label,
            SettingField::dropdown(
                choices
                    .iter()
                    .map(|c| (SharedString::from(c.value), SharedString::from(c.label)))
                    .collect(),
                move |cx| {
                    SharedString::from(
                        setting(cx, &a, key)
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default(),
                    )
                },
                move |v, cx| set_setting(cx, &b, key, toml::Value::String(v.to_string())),
            ),
        ),
        FieldKind::Columns(choices) => SettingItem::new(
            field.label,
            SettingField::render(move |_, _, cx| {
                let current: Vec<String> = setting(cx, &a, key)
                    .and_then(|v| v.as_array().cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                let mut col = v_flex().gap_1();
                for (ix, choice) in choices.iter().enumerate() {
                    let on = current.iter().any(|c| c == choice.value);
                    let (id, current) = (b.clone(), current.clone());
                    col = col.child(
                        Checkbox::new(SharedString::from(format!("{key}-{ix}")))
                            .label(choice.label)
                            .checked(on)
                            .on_click(move |checked, _, cx| {
                                // Keep the schema's order.
                                let next: Vec<toml::Value> = choices
                                    .iter()
                                    .filter(|c| {
                                        if c.value == choice.value {
                                            *checked
                                        } else {
                                            current.iter().any(|v| v == c.value)
                                        }
                                    })
                                    .map(|c| toml::Value::String(c.value.to_owned()))
                                    .collect();
                                set_setting(cx, &id, key, toml::Value::Array(next));
                            }),
                    );
                }
                col
            }),
        ),
        FieldKind::Text | FieldKind::ImagePath => SettingItem::new(
            field.label,
            SettingField::input(
                move |cx| {
                    SharedString::from(
                        setting(cx, &a, key)
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default(),
                    )
                },
                move |v, cx| set_setting(cx, &b, key, toml::Value::String(v.to_string())),
            ),
        ),
        FieldKind::Colour => SettingItem::new(
            field.label,
            draft_input(
                format!("widget-colour-{id}-{key}"),
                None,
                move |cx| {
                    SharedString::from(
                        setting(cx, &a, key)
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default(),
                    )
                },
                move |v, cx| {
                    // Empty means the theme colour; partial input waits until
                    // it is a valid #RRGGBB.
                    let v = v.trim();
                    if v.is_empty() || v.parse::<HexColour>().is_ok() {
                        set_setting(cx, &b, key, toml::Value::String(v.to_owned()));
                    }
                },
            ),
        )
        .description(if field.help.is_empty() {
            "Hex colour such as #3DA5FF. Leave empty for the theme colour."
        } else {
            field.help
        }),
        _ => SettingItem::render(|_, _, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Edit this setting in the profile file.")
        }),
    };
    if field.help.is_empty() {
        item
    } else {
        item.description(field.help)
    }
}

/// The id of the layout map's item, revealed by [`open_layout`].
const LAYOUT_ITEM: &str = "layout-map";

/// A screen's name with its size, as the dropdowns and the map show it.
fn screen_label(screen: &Screen, number: usize) -> String {
    format!(
        "{} · {}×{}",
        screen.name(number),
        screen.key.width,
        screen.key.height
    )
}

/// A dropdown that moves a widget to another screen. A widget whose screen
/// is unplugged shows "Not connected" until the user picks one (PLAT-13).
fn screen_item(
    title: impl Into<SharedString>,
    w: &WidgetInstance,
    screens: &[Screen],
) -> SettingItem {
    let mut choices: Vec<(SharedString, SharedString)> = screens
        .iter()
        .enumerate()
        .map(|(i, s)| (i.to_string().into(), screen_label(s, i + 1).into()))
        .collect();
    if !screens.iter().any(|s| s.key == w.monitor) {
        choices.push(("missing".into(), "Not connected".into()));
    }
    let (get, set) = (w.id.clone(), w.id.clone());
    SettingItem::new(
        title,
        SettingField::dropdown(
            choices,
            move |cx| {
                let monitor = widget(cx, &get, |w| Some(w.monitor.clone()));
                read(cx, |c| {
                    c.screens()
                        .iter()
                        .position(|s| Some(&s.key) == monitor.as_ref())
                        .map(|i| SharedString::from(i.to_string()))
                })
                .unwrap_or_else(|| "missing".into())
            },
            move |value, cx| {
                let Ok(index) = value.parse::<usize>() else {
                    return;
                };
                let id = set.clone();
                update(cx, move |c, cx| {
                    if let Some(key) = c.screens().get(index).map(|s| s.key.clone()) {
                        c.move_widget_to_screen(&id, &key, cx);
                    }
                });
            },
        ),
    )
}

/// Widgets > Layout: every screen and widget on one map, to arrange them
/// before driving, with or without the sim (EDIT-01, EDIT-03, EDIT-05).
fn layout_page(map: &Entity<LayoutMap>, screens: &[Screen], cx: &App) -> SettingPage {
    let tools = SettingGroup::new().item(SettingItem::render(|_, _, cx| {
        let (editing, can_undo, can_redo, shortcut) = read(cx, |c| {
            (
                c.is_editing(),
                c.can_undo(),
                c.can_redo(),
                c.config().hotkeys.toggle_edit_mode.clone(),
            )
        });
        let edit_tip = if shortcut.trim().is_empty() {
            "Shows the widgets on your screens to move and resize them there.".to_owned()
        } else {
            format!("Shows the widgets on your screens to move and resize them there. Shortcut: {shortcut}")
        };
        h_flex()
            .gap_2()
            .flex_wrap()
            .child(
                button("layout-edit", if editing { "Done editing" } else { "Edit on screen" })
                    .tooltip(edit_tip)
                    .on_click(|_, _, cx| update(cx, |c, cx| c.toggle_editing(cx))),
            )
            .child(
                button("layout-add", "Add widget").dropdown_menu(|menu, _, _| {
                    WidgetKind::ALL.into_iter().fold(menu, |menu, kind| {
                        menu.item(PopupMenuItem::new(kind.display_name()).on_click(
                            move |_, _, cx| {
                                update(cx, move |c, cx| {
                                    if let Some(key) = c.screens().first().map(|s| s.key.clone()) {
                                        c.add_widget(kind, &key, cx);
                                    }
                                });
                            },
                        ))
                    })
                }),
            )
            .child(
                Button::new("layout-undo")
                    .small()
                    .ghost()
                    .label("Undo")
                    .disabled(!can_undo)
                    .on_click(|_, _, cx| update(cx, |c, cx| c.undo(cx))),
            )
            .child(
                Button::new("layout-redo")
                    .small()
                    .ghost()
                    .label("Redo")
                    .disabled(!can_redo)
                    .on_click(|_, _, cx| update(cx, |c, cx| c.redo(cx))),
            )
    }));

    let map = map.clone();
    let canvas = section("Screens", Some("Drag a widget to move it, onto another screen too. Double-click a widget to open its settings. New widgets go on the main screen."))
        .item(
            SettingItem::render(move |_, _, _| div().w_full().child(map.clone()))
                .id(SharedString::from(LAYOUT_ITEM)),
        )
        .item(SettingItem::render(|_, _, cx| {
            let missing = read(cx, |c| {
                c.active().map_or(0, |p| {
                    p.widgets
                        .iter()
                        .filter(|w| !c.screens().iter().any(|s| s.key == w.monitor))
                        .count()
                })
            });
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .when(missing == 1, |el| {
                    el.child("1 widget is on a screen that is not connected. Choose a screen for it below.")
                })
                .when(missing > 1, |el| {
                    el.child(format!(
                        "{missing} widgets are on a screen that is not connected. Choose a screen for them below."
                    ))
                })
        }));

    let widgets = active_widgets(cx);
    let mut list = section(
        "Screen for each widget",
        Some("The same moves as the map, from the keyboard."),
    );
    if widgets.is_empty() {
        list = list.item(SettingItem::render(|_, _, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No widgets yet. Use Add widget to place one on the main screen.")
        }));
    }
    for w in &widgets {
        list = list.item(screen_item(widget_title(w, &widgets), w, screens));
    }

    SettingPage::new("Layout")
        .resettable(false)
        .description("Place your widgets on your screens. Changes apply straight away.")
        .groups([tools, canvas, list])
}

fn widget_page(instance: &WidgetInstance, title: String, screens: &[Screen]) -> SettingPage {
    let id = instance.id.clone();
    let kind: WidgetKind = instance.kind;
    let i = |s: &str| (id.clone(), s.to_owned());
    let (e1, e2) = i("enabled");
    let (l1, _) = i("locked");
    let l2 = id.clone();
    let (s1, s2) = (id.clone(), id.clone());
    let (o1, o2) = (id.clone(), id.clone());
    let (h1, h2) = (id.clone(), id.clone());
    let (k1, k2) = (id.clone(), id.clone());
    let remove = id.clone();
    let _ = e2;
    let (en1, en2) = (id.clone(), id.clone());

    let placement = section("Placement and visibility", None)
        .item(
            SettingItem::new(
                "Enabled",
                SettingField::switch(
                    move |cx| widget(cx, &en1, |w| w.enabled),
                    move |v, cx| edit(cx, &en2, |w| w.enabled = v),
                ),
            )
            .id(SharedString::from(format!("inspect-{}", e1))),
        )
        .item(screen_item("Screen", instance, screens))
        .item(SettingItem::new(
            "Locked",
            SettingField::switch(
                move |cx| widget(cx, &l1, |w| w.locked),
                move |v, cx| edit(cx, &l2, |w| w.locked = v),
            ),
        ))
        .item(visibility_item(&id))
        .item(session_toggle(&id, "In races", |v| &mut v.race))
        .item(session_toggle(&id, "In lone qualifying", |v| &mut v.lone_qualify))
        .item(session_toggle(&id, "In open qualifying", |v| &mut v.open_qualify))
        .item(session_toggle(&id, "In practice", |v| &mut v.practice))
        .item(session_toggle(&id, "In offline testing", |v| &mut v.offline_testing))
        .item(SettingItem::new(
            "Scale",
            SettingField::number_input(
                NumberFieldOptions { min: 0.25, max: 4.0, step: 0.05 },
                move |cx| widget(cx, &s1, |w| w.scale),
                move |v, cx| edit(cx, &s2, |w| w.scale = v),
            ),
        ))
        .item(
            SettingItem::new(
                "Opacity (%)",
                SettingField::number_input(
                    NumberFieldOptions { min: 0.0, max: 100.0, step: 5.0 },
                    move |cx| widget(cx, &o1, |w| w.opacity.unwrap_or(1.0) * 100.0),
                    move |v, cx| edit(cx, &o2, |w| w.opacity = Some((v / 100.0).clamp(0.0, 1.0))),
                ),
            )
            .description("Overrides the theme's background opacity for this widget."),
        )
        .item(
            SettingItem::new(
                "Updates per second",
                SettingField::number_input(
                    NumberFieldOptions {
                        min: 1.0,
                        max: f64::from(slipstream_config::MAX_WIDGET_HZ),
                        step: 1.0,
                    },
                    move |cx| widget(cx, &h1, |w| f64::from(w.update_hz.unwrap_or_else(|| default_hz(w.kind)))),
                    move |v, cx| {
                        let hz = v.round().max(1.0) as u32;
                        edit(cx, &h2, |w| {
                            w.update_hz = (hz != default_hz(w.kind)).then_some(hz);
                        });
                    },
                ),
            )
            .description("Lower values save CPU. Safety widgets (radar, flags, pit limiter) are never slowed below 60."),
        )
        .item(
            SettingItem::new(
                "Shortcut",
                draft_input(
                    format!("widget-hotkey-{id}"),
                    Some(SHORTCUT_SETTLE),
                    move |cx| SharedString::from(read(cx, |c| c.config().hotkeys.widgets.get(&k1).cloned()).unwrap_or_default()),
                    move |v, cx| {
                        let combo = v.trim().to_owned();
                        let id = k2.clone();
                        if combo.is_empty() {
                            set_config(cx, move |c| {
                                c.hotkeys.widgets.remove(&id);
                            });
                        } else if crate::hotkeys::parse(&combo).is_ok() {
                            set_config(cx, move |c| {
                                c.hotkeys.widgets.insert(id, combo);
                            });
                        }
                    },
                ),
            )
            .description("Shows or hides this widget, for example Ctrl+Alt+R."),
        );

    let schema = schema_for(kind);
    let mut settings = section(format!("{} settings", kind.display_name()), None);
    for field in schema {
        settings = settings.item(schema_item(&id, field));
    }
    if schema.is_empty() {
        settings = settings.item(SettingItem::render(|_, _, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("This widget has no settings of its own.")
        }));
    }

    let danger = SettingGroup::new().item(SettingItem::render(move |_, _, _| {
        let id = remove.clone();
        Button::new("remove-widget")
            .small()
            .outline()
            .danger()
            .label("Remove this widget")
            .on_click(move |_, _, cx| {
                let id = id.clone();
                update(cx, move |c, cx| {
                    c.edit_profile(cx, |p| {
                        p.remove_widget(&id);
                    });
                });
            })
    }));

    SettingPage::new(title)
        .resettable(false)
        .description(format!("Id: {id}. Undo with Ctrl+Z in edit mode."))
        .groups([placement, settings, danger])
}

fn active_widgets(cx: &App) -> Vec<WidgetInstance> {
    read(cx, |c| {
        c.active().map(|p| p.widgets.clone()).unwrap_or_default()
    })
}

/// The name a widget goes by in the sidebar and the Layout list: its kind,
/// its id when the profile has more than one of that kind, and "off" in
/// words, so the state is not shown by dimming alone (NFR-30).
fn widget_title(w: &WidgetInstance, widgets: &[WidgetInstance]) -> String {
    let same = widgets.iter().filter(|o| o.kind == w.kind).count();
    let mut title = w.kind.display_name().to_owned();
    if same > 1 {
        title = format!("{title} ({})", w.id);
    }
    if !w.enabled {
        title.push_str(" · off");
    }
    title
}

fn widget_pages(screens: &[Screen], cx: &App) -> Vec<SettingPage> {
    let widgets = active_widgets(cx);
    widgets
        .iter()
        .map(|w| widget_page(w, widget_title(w, &widgets), screens))
        .collect()
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Reveal what was asked for: a widget (double-click in edit mode or
        // on the layout map) or the Layout page (tray).
        if let Some(item) = cx.default_global::<SettingsWindow>().reveal.take() {
            let state = self.state.clone();
            window.defer(cx, move |_, cx| {
                state.update(cx, |s, cx| s.reveal_item(item, cx));
            });
        }
        let screens: Vec<Screen> = read(cx, |c| c.screens().to_vec());
        let theme = cx.theme().clone();
        let settings = Settings::new("slipstream-settings")
            .state(&self.state)
            .sidebar_width(px(240.))
            .page(general_page())
            .page(profiles_page(&self.drafts))
            .page(streaming_page(cx))
            .page(theme_page())
            .page(hotkeys_page())
            .page(advanced_page())
            .section(
                SettingSection::new("Widgets").pages(
                    std::iter::once(layout_page(&self.layout_map, &screens, cx))
                        .chain(widget_pages(&screens, cx)),
                ),
            );
        div()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(settings)
    }
}

trait SelectedExt {
    fn when_selected(self, selected: bool) -> Self;
}

impl SelectedExt for Button {
    fn when_selected(self, selected: bool) -> Self {
        if selected {
            self.primary()
        } else {
            self.outline()
        }
    }
}
