//! W9 Radar Bars: a bar on each side with a car alongside, doubled for two
//! cars, with an optional block showing how far along the car is.
//!
//! A safety signal: it follows `CarLeftRight` exactly, at the sim rate, with
//! no smoothing, and never shows in the pit lane. The optional sticky time
//! holds a bar for a moment after the car clears; it is off by default and
//! only ever extends a bar, never delays one. The SDK gives no lateral
//! position, so this is not a circular radar (PRD W9 note).

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement, ParentElement, Styled, Window, div, relative,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;

use crate::palette::{HudPalette, custom_colour};
use crate::rate::hz;
use crate::settings::{ChoiceOption, FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

const PLACEMENTS: &[ChoiceOption] = &[
    ChoiceOption::new("split", "At the widget's edges"),
    ChoiceOption::new("compact", "Side by side"),
];

/// Longest sticky time, in milliseconds.
const STICKY_MAX_MS: u32 = 2000;

/// Distance over which the distance block moves from the bar's end to its
/// centre, in metres (about one car length either side).
const DISTANCE_RANGE_M: f32 = 15.0;

/// Radar bar settings (W9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct RadarSettings {
    /// `split` or `compact`.
    pub placement: String,
    /// Show where the nearest car is along the bar.
    pub distance_fill: bool,
    /// How long a bar stays lit after the car clears, in milliseconds
    /// (0-2000; 0 follows the sim exactly).
    pub sticky_ms: u32,
    /// Bar colour (`#RRGGBB`); empty uses the theme's radar colour.
    pub colour: String,
}

impl Default for RadarSettings {
    fn default() -> Self {
        Self {
            placement: "split".into(),
            distance_fill: true,
            sticky_ms: 0,
            colour: String::new(),
        }
    }
}

impl WidgetSettings for RadarSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("placement", "Placement", FieldKind::Choice(PLACEMENTS)),
            SettingField::new("distance_fill", "Distance block", FieldKind::Toggle),
            SettingField::new(
                "sticky_ms",
                "Sticky time (ms)",
                FieldKind::Integer {
                    min: 0,
                    max: STICKY_MAX_MS as i64,
                    step: 100,
                },
            )
            .with_help("Keeps a bar lit after the car clears. 0 follows the sim exactly."),
            SettingField::new("colour", "Bar colour", FieldKind::Colour),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        self.sticky_ms = self.sticky_ms.min(STICKY_MAX_MS);
    }
}

/// What the radar shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarView {
    pub left: u8,
    pub right: u8,
    /// Nearest car's position along the bar: −1 (behind) .. 1 (ahead).
    pub offset: Option<f32>,
}

/// W9.
pub struct RadarBars;

impl Widget for RadarBars {
    type Settings = RadarSettings;
    type View = RadarView;

    const KIND: WidgetKind = WidgetKind::RadarBars;
    const DEFAULT_HZ: u32 = hz::REALTIME;

    fn present(snapshot: &RaceSnapshot, settings: &RadarSettings, _: &PresentEnv) -> RadarView {
        let radar = &snapshot.radar;
        if radar.suppressed {
            return RadarView {
                left: 0,
                right: 0,
                offset: None,
            };
        }
        let sticky = f64::from(settings.sticky_ms.min(STICKY_MAX_MS)) / 1000.0;
        // A side with no car stays lit (one bar) while its last car cleared
        // less than `sticky` ago.
        let hold = |count: u8, seen: Option<f64>| {
            if count > 0 {
                return count.min(2);
            }
            let age = seen.map(|t| snapshot.session_time - t);
            u8::from(sticky > 0.0 && age.is_some_and(|a| (0.0..=sticky).contains(&a)))
        };
        RadarView {
            left: hold(radar.left, radar.left_seen),
            right: hold(radar.right, radar.right_seen),
            offset: radar
                .nearest_m
                .filter(|m| m.is_finite())
                .map(|m| (m / DISTANCE_RANGE_M).clamp(-1.0, 1.0)),
        }
    }

    fn render(
        view: &RadarView,
        settings: &RadarSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let offset = settings.distance_fill.then_some(view.offset).flatten();
        let colour = custom_colour(&settings.colour, palette.radar);
        let side = |count: u8| side_bars(count, offset, colour, palette);
        // Transparent container: the bars float over the track.
        let row = div().size_full().flex().items_stretch();
        if settings.placement == "compact" {
            row.justify_center()
                .gap_4()
                .child(side(view.left))
                .child(side(view.right))
                .into_any_element()
        } else {
            row.justify_between()
                .child(side(view.left))
                .child(side(view.right))
                .into_any_element()
        }
    }
}

fn side_bars(count: u8, offset: Option<f32>, colour: Hsla, palette: &HudPalette) -> Div {
    div()
        .flex()
        .gap_1()
        .h_full()
        .children((0..2u8).map(move |ix| {
            let lit = ix < count;
            div()
                .relative()
                .w_3()
                .h_full()
                .rounded(palette.radius)
                .when(lit, |this| {
                    let bar = this.bg(colour.opacity(0.85));
                    match offset {
                        // The block sits higher on the bar when the car is ahead.
                        Some(offset) => bar.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .h(relative(0.3))
                                .top(relative(0.35 - offset * 0.35))
                                .rounded(palette.radius)
                                .bg(palette.foreground),
                        ),
                        None => bar,
                    }
                })
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppressed_in_the_pit_lane() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.radar.left = 1;
        snapshot.radar.suppressed = true;
        let view = RadarBars::present(&snapshot, &RadarSettings::default(), &PresentEnv::default());
        assert_eq!((view.left, view.right), (0, 0));
    }

    #[test]
    fn sticky_time_holds_a_cleared_side_only_when_set() {
        let mut snapshot = RaceSnapshot {
            session_time: 100.0,
            ..RaceSnapshot::default()
        };
        snapshot.radar.left_seen = Some(99.6);
        let off = RadarBars::present(&snapshot, &RadarSettings::default(), &PresentEnv::default());
        assert_eq!(off.left, 0, "0 ms follows the sim exactly");
        let settings = RadarSettings {
            sticky_ms: 500,
            ..RadarSettings::default()
        };
        assert_eq!(
            RadarBars::present(&snapshot, &settings, &PresentEnv::default()).left,
            1
        );
        snapshot.session_time = 100.2;
        assert_eq!(
            RadarBars::present(&snapshot, &settings, &PresentEnv::default()).left,
            0
        );
        // A replay seek backwards never lights a bar.
        snapshot.session_time = 50.0;
        assert_eq!(
            RadarBars::present(&snapshot, &settings, &PresentEnv::default()).left,
            0
        );
    }

    #[test]
    fn follows_car_left_right_exactly() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.radar.left = 2;
        snapshot.radar.right = 1;
        snapshot.radar.nearest_m = Some(30.0);
        let view = RadarBars::present(&snapshot, &RadarSettings::default(), &PresentEnv::default());
        assert_eq!((view.left, view.right), (2, 1));
        assert_eq!(view.offset, Some(1.0));
    }
}
