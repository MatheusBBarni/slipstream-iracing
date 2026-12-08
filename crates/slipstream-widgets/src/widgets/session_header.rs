//! W2 Session Header: temperatures, session time, type, time of day,
//! incidents and the session's fastest lap.

use gpui_kit::{AnyElement, App, IntoElement, ParentElement, SharedString, Styled, Window, div};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;

use crate::palette::HudPalette;
use crate::parts::{caption, figure, panel};
use crate::rate::hz;
use crate::settings::{ChoiceOption, FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

/// The items the header can show, in their default order.
pub const ITEMS: &[ChoiceOption] = &[
    ChoiceOption::new("temps", "Temperatures"),
    ChoiceOption::new("time", "Session time"),
    ChoiceOption::new("session", "Session type"),
    ChoiceOption::new("time_of_day", "Time of day"),
    ChoiceOption::new("incidents", "Incidents"),
    ChoiceOption::new("fastest_lap", "Fastest lap"),
];

/// Session header settings (W2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SessionHeaderSettings {
    /// Items to show, in order (keys of [`ITEMS`]).
    pub items: Vec<String>,
    /// Remaining instead of elapsed time.
    pub remaining: bool,
}

impl Default for SessionHeaderSettings {
    fn default() -> Self {
        Self {
            items: ITEMS.iter().map(|item| item.value.to_owned()).collect(),
            remaining: true,
        }
    }
}

impl WidgetSettings for SessionHeaderSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("items", "Items", FieldKind::Columns(ITEMS)),
            SettingField::new("remaining", "Show time remaining", FieldKind::Toggle)
                .with_help("Off shows elapsed time."),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        self.items
            .retain(|key| ITEMS.iter().any(|item| item.value == key));
        self.items.dedup();
    }
}

/// One header item.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderItem {
    pub key: &'static str,
    pub label: SharedString,
    pub value: SharedString,
    pub highlight: bool,
}

/// What the header shows.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionHeaderView {
    pub items: Vec<HeaderItem>,
}

/// W2.
pub struct SessionHeader;

impl Widget for SessionHeader {
    type Settings = SessionHeaderSettings;
    type View = SessionHeaderView;

    const KIND: WidgetKind = WidgetKind::SessionHeader;
    const DEFAULT_HZ: u32 = hz::SLOW;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &SessionHeaderSettings,
        env: &PresentEnv,
    ) -> SessionHeaderView {
        let session = &snapshot.session;
        let units = env.units;
        let temp = |t: Option<f32>| match t {
            Some(t) => format!("{:.0}{}", units.temp(t), units.temp_label()),
            None => format::MISSING.to_owned(),
        };
        let items = settings
            .items
            .iter()
            .filter_map(|key| {
                let item = |key, label: &str, value: String| HeaderItem {
                    key,
                    label: label.to_owned().into(),
                    value: value.into(),
                    highlight: false,
                };
                Some(match key.as_str() {
                    "temps" => item(
                        "temps",
                        "Air / track",
                        format!("{} / {}", temp(session.air_temp), temp(session.track_temp)),
                    ),
                    "time" => {
                        if let Some(laps) = session.laps_remaining.filter(|_| settings.remaining) {
                            item("time", "Laps left", laps.max(0).to_string())
                        } else if settings.remaining && session.remaining.is_some() {
                            item("time", "Remaining", format::clock(session.remaining))
                        } else {
                            item("time", "Elapsed", format::clock(Some(session.elapsed)))
                        }
                    }
                    "session" => item(
                        "session",
                        "Session",
                        session.session_type.label().to_owned(),
                    ),
                    "time_of_day" => item(
                        "time_of_day",
                        "Time of day",
                        format::time_of_day(session.time_of_day),
                    ),
                    "incidents" => item(
                        "incidents",
                        "Incidents",
                        session
                            .incidents
                            .map_or_else(|| format::MISSING.to_owned(), |n| format!("{n}x")),
                    ),
                    "fastest_lap" => {
                        let value = match &session.fastest_lap {
                            Some(fastest) => {
                                let who = fastest
                                    .driver
                                    .as_ref()
                                    .map(|d| format!("{} {} ", d.short_name, d.brand))
                                    .unwrap_or_default();
                                format!("{who}{}", format::lap_time(Some(fastest.time), 3))
                            }
                            None => format::MISSING.to_owned(),
                        };
                        HeaderItem {
                            highlight: session.fastest_lap.is_some(),
                            ..item("fastest_lap", "Fastest lap", value)
                        }
                    }
                    _ => return None,
                })
            })
            .collect();
        SessionHeaderView { items }
    }

    fn render(
        view: &SessionHeaderView,
        _: &SessionHeaderSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        panel(palette)
            .flex()
            .items_center()
            .gap_4()
            .px_3()
            .children(view.items.iter().map(|item| {
                div()
                    .flex()
                    .items_baseline()
                    .gap_1()
                    .min_w_0()
                    .child(caption(item.label.clone(), palette))
                    .child(figure(item.value.clone()).text_color(if item.highlight {
                        palette.session_best
                    } else {
                        palette.foreground
                    }))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_follow_the_configured_order() {
        let settings = SessionHeaderSettings {
            items: vec!["incidents".into(), "temps".into()],
            remaining: false,
        };
        let mut snapshot = RaceSnapshot::default();
        snapshot.session.incidents = Some(4);
        snapshot.session.air_temp = Some(21.0);
        snapshot.session.track_temp = Some(31.4);
        let view = SessionHeader::present(&snapshot, &settings, &PresentEnv::default());
        let keys: Vec<_> = view.items.iter().map(|item| item.key).collect();
        assert_eq!(keys, ["incidents", "temps"]);
        assert_eq!(view.items[0].value.as_ref(), "4x");
        assert_eq!(view.items[1].value.as_ref(), "21°C / 31°C");
    }

    #[test]
    fn unknown_items_are_dropped_on_read() {
        let mut settings = SessionHeaderSettings {
            items: vec!["bogus".into(), "time".into()],
            remaining: true,
        };
        settings.normalise();
        assert_eq!(settings.items, ["time"]);
    }
}
