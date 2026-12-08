//! W12 Pitlane Helper: pit speed limit, current speed against it, a limiter
//! warning, distance to the pit box and cars in the pit lane ahead.
//! The limiter state is a safety signal: never smoothed.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;

use crate::palette::HudPalette;
use crate::parts::{figure, panel, stat};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

/// Pit helper settings (W12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PitHelperSettings {
    /// Show only on pit road (and approaching it).
    pub only_on_pit_road: bool,
}

impl Default for PitHelperSettings {
    fn default() -> Self {
        Self {
            only_on_pit_road: true,
        }
    }
}

impl WidgetSettings for PitHelperSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[SettingField::new(
            "only_on_pit_road",
            "Only on pit road",
            FieldKind::Toggle,
        )];
        FIELDS
    }
}

/// The limiter warning, with its text (NFR-30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimiterAlert {
    /// On pit road with the limiter on and under the limit.
    Ok,
    /// On pit road without the limiter.
    LimiterOff,
    /// Over the limit.
    Speeding,
    /// Not on pit road.
    None,
}

/// What the pit helper shows.
#[derive(Debug, Clone, PartialEq)]
pub struct PitHelperView {
    pub visible: bool,
    pub limit: SharedString,
    pub speed: SharedString,
    pub unit: &'static str,
    pub alert: LimiterAlert,
    pub box_distance: SharedString,
    pub cars_ahead: SharedString,
}

/// W12.
pub struct PitHelper;

impl Widget for PitHelper {
    type Settings = PitHelperSettings;
    type View = PitHelperView;

    const KIND: WidgetKind = WidgetKind::PitHelper;
    const DEFAULT_HZ: u32 = hz::REALTIME;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &PitHelperSettings,
        env: &PresentEnv,
    ) -> PitHelperView {
        let pit = &snapshot.pit;
        let units = env.units;
        // `units.speed` takes m/s; the pit state carries km/h.
        let speed = |kph: f32| units.speed(kph / 3.6);
        let alert = if !pit.on_pit_road {
            LimiterAlert::None
        } else if pit.over_limit {
            LimiterAlert::Speeding
        } else if !pit.limiter_on {
            LimiterAlert::LimiterOff
        } else {
            LimiterAlert::Ok
        };
        PitHelperView {
            visible: pit.on_pit_road || !settings.only_on_pit_road,
            limit: pit
                .speed_limit_kph
                .map_or_else(
                    || format::MISSING.to_owned(),
                    |l| format!("{:.0}", speed(l)),
                )
                .into(),
            speed: format!("{:.0}", speed(pit.speed_kph).max(0.0)).into(),
            unit: units.speed_label(),
            alert,
            box_distance: pit
                .distance_to_box_m
                .filter(|d| d.is_finite())
                .map_or_else(
                    || format::MISSING.to_owned(),
                    |d| format!("{:.0} m", d.max(0.0)),
                )
                .into(),
            cars_ahead: pit.cars_in_pit_lane_ahead.to_string().into(),
        }
    }

    fn render(
        view: &PitHelperView,
        _: &PitHelperSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        if !view.visible {
            return div().size_full().into_any_element();
        }
        let (banner, colour) = match view.alert {
            LimiterAlert::Speeding => (Some("SLOW DOWN"), palette.slower),
            LimiterAlert::LimiterOff => (Some("LIMITER OFF"), palette.warning),
            LimiterAlert::Ok => (Some("LIMITER ON"), palette.faster),
            LimiterAlert::None => (None, palette.foreground),
        };
        panel(palette)
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .when_some(banner, |this, text| {
                this.child(
                    div()
                        .flex()
                        .justify_center()
                        .rounded(palette.radius)
                        .py_1()
                        .bg(colour)
                        .text_color(palette.flag.dark_text)
                        .font_weight(FontWeight::BOLD)
                        .child(text),
                )
            })
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        figure(view.speed.clone())
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(colour),
                    )
                    .child(
                        div()
                            .text_color(palette.muted_foreground)
                            .child(format!("/ {} {}", view.limit, view.unit)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(stat("To box", view.box_distance.clone(), None, palette))
                    .child(stat(
                        "Cars ahead in lane",
                        view.cars_ahead.clone(),
                        None,
                        palette,
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_alerts() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.pit.on_pit_road = true;
        snapshot.pit.speed_limit_kph = Some(60.0);
        snapshot.pit.speed_kph = 58.0;
        let settings = PitHelperSettings::default();
        let env = PresentEnv::default();
        assert_eq!(
            PitHelper::present(&snapshot, &settings, &env).alert,
            LimiterAlert::LimiterOff
        );
        snapshot.pit.limiter_on = true;
        assert_eq!(
            PitHelper::present(&snapshot, &settings, &env).alert,
            LimiterAlert::Ok
        );
        snapshot.pit.over_limit = true;
        assert_eq!(
            PitHelper::present(&snapshot, &settings, &env).alert,
            LimiterAlert::Speeding
        );
        let view = PitHelper::present(&snapshot, &settings, &env);
        assert_eq!(view.limit.as_ref(), "60");
    }

    #[test]
    fn hidden_off_pit_road_by_default() {
        let view = PitHelper::present(
            &RaceSnapshot::default(),
            &PitHelperSettings::default(),
            &PresentEnv::default(),
        );
        assert!(!view.visible);
        assert_eq!(view.alert, LimiterAlert::None);
    }
}
