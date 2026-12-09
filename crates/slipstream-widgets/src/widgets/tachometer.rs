//! W6 Tachometer and shift lights: RPM bar or LED row with the car's shift
//! zones and blink at the shift point, RPM, speed, gear and optional temps.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, Window,
    div, relative, rems,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;
use slipstream_model::snapshot::ShiftState;

use crate::palette::{HudPalette, custom_colour};
use crate::parts::{caption, figure, panel};
use crate::rate::hz;
use crate::settings::{ChoiceOption, FieldKind, SettingField, WidgetSettings, clamp_u32};
use crate::widget::{PresentEnv, Widget};

const STYLES: &[ChoiceOption] = &[
    ChoiceOption::new("bar", "RPM bar"),
    ChoiceOption::new("leds", "LED row"),
];

/// Tachometer settings (W6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct TachometerSettings {
    /// `bar` or `leds`.
    pub style: String,
    pub led_count: u32,
    pub show_temps: bool,
    /// Zone colours (`#RRGGBB`); empty uses the theme colour.
    pub early_colour: String,
    pub near_colour: String,
    pub shift_colour: String,
    pub blink_colour: String,
}

impl TachometerSettings {
    /// The theme palette with this widget's zone colours.
    fn palette(&self, base: &HudPalette) -> HudPalette {
        let mut palette = *base;
        palette.shift_early = custom_colour(&self.early_colour, base.shift_early);
        palette.shift_near = custom_colour(&self.near_colour, base.shift_near);
        palette.shift_now = custom_colour(&self.shift_colour, base.shift_now);
        palette.shift_blink = custom_colour(&self.blink_colour, base.shift_blink);
        palette
    }
}

impl Default for TachometerSettings {
    fn default() -> Self {
        Self {
            style: "bar".into(),
            led_count: 12,
            show_temps: false,
            early_colour: String::new(),
            near_colour: String::new(),
            shift_colour: String::new(),
            blink_colour: String::new(),
        }
    }
}

impl WidgetSettings for TachometerSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("style", "Style", FieldKind::Choice(STYLES)),
            SettingField::new(
                "led_count",
                "LEDs",
                FieldKind::Integer {
                    min: 4,
                    max: 20,
                    step: 1,
                },
            ),
            SettingField::new("show_temps", "Oil and water temperature", FieldKind::Toggle),
            SettingField::new("early_colour", "Early zone colour", FieldKind::Colour),
            SettingField::new("near_colour", "Near zone colour", FieldKind::Colour),
            SettingField::new("shift_colour", "Shift colour", FieldKind::Colour),
            SettingField::new("blink_colour", "Over-rev colour", FieldKind::Colour),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_u32(&mut self.led_count, 4, 20);
    }
}

/// What the tachometer shows. Never smoothed: it follows the sim exactly.
#[derive(Debug, Clone, PartialEq)]
pub struct TachometerView {
    pub gear: SharedString,
    pub rpm: SharedString,
    pub speed: SharedString,
    pub speed_unit: &'static str,
    /// 0..1 fill.
    pub fill: f32,
    pub state: ShiftState,
    /// Blink phase: true on the lit half of the blink period.
    pub blink_on: bool,
    pub oil: SharedString,
    pub water: SharedString,
}

/// Blink period for the over-rev lights.
const BLINK_HZ: f64 = 8.0;

/// W6.
pub struct Tachometer;

impl Widget for Tachometer {
    type Settings = TachometerSettings;
    type View = TachometerView;

    const KIND: WidgetKind = WidgetKind::Tachometer;
    const DEFAULT_HZ: u32 = hz::REALTIME;

    fn present(
        snapshot: &RaceSnapshot,
        _: &TachometerSettings,
        env: &PresentEnv,
    ) -> TachometerView {
        let car = &snapshot.car;
        let units = env.units;
        let temp = |t: Option<f32>| {
            t.map_or_else(
                || format::MISSING.to_owned(),
                |t| format!("{:.0}{}", units.temp(t), units.temp_label()),
            )
        };
        TachometerView {
            gear: format::gear(car.gear).into(),
            rpm: format!("{:.0}", car.rpm.max(0.0)).into(),
            speed: format!("{:.0}", units.speed(car.speed).max(0.0)).into(),
            speed_unit: units.speed_label(),
            fill: if car.shift_fraction.is_finite() {
                car.shift_fraction.clamp(0.0, 1.0)
            } else {
                0.0
            },
            state: car.shift_state,
            blink_on: (snapshot.session_time * BLINK_HZ * 2.0).floor() as i64 % 2 == 0,
            oil: temp(car.oil_temp).into(),
            water: temp(car.water_temp).into(),
        }
    }

    fn render(
        view: &TachometerView,
        settings: &TachometerSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let palette = &settings.palette(palette);
        let lights = if settings.style == "leds" {
            led_row(view, settings.led_count, palette).into_any_element()
        } else {
            rpm_bar(view, palette).into_any_element()
        };
        panel(palette)
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .child(
                figure(view.gear.clone())
                    .text_size(rems(2.5))
                    .font_weight(FontWeight::BOLD)
                    .w_8()
                    .flex()
                    .justify_center()
                    .text_color(gear_colour(view, palette)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap_1()
                    .min_w_0()
                    .child(lights)
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .items_baseline()
                            .child(figure(view.rpm.clone()).font_weight(FontWeight::SEMIBOLD))
                            .child(caption("rpm", palette))
                            .child(figure(view.speed.clone()).font_weight(FontWeight::SEMIBOLD))
                            .child(caption(view.speed_unit, palette))
                            .when(settings.show_temps, |this| {
                                this.child(caption("Oil", palette))
                                    .child(figure(view.oil.clone()))
                                    .child(caption("Water", palette))
                                    .child(figure(view.water.clone()))
                            }),
                    ),
            )
            .into_any_element()
    }
}

/// Zone colour for a position along the lights (0..1 of first → last RPM).
fn zone_colour(at: f32, palette: &HudPalette) -> Hsla {
    if at < 0.6 {
        palette.shift_early
    } else if at < 0.85 {
        palette.shift_near
    } else {
        palette.shift_now
    }
}

fn lit_colour(view: &TachometerView, at: f32, palette: &HudPalette) -> Option<Hsla> {
    match view.state {
        ShiftState::Off => None,
        ShiftState::Blink if !view.blink_on => None,
        ShiftState::Blink => Some(palette.shift_blink),
        ShiftState::Shift => Some(palette.shift_now),
        ShiftState::Building => (at <= view.fill).then(|| zone_colour(at, palette)),
    }
}

fn gear_colour(view: &TachometerView, palette: &HudPalette) -> Hsla {
    match view.state {
        ShiftState::Shift => palette.shift_now,
        ShiftState::Blink => palette.shift_blink,
        _ => palette.foreground,
    }
}

/// A continuous bar: zone colours up to the fill; solid shift colour at the
/// shift point; flashing past the blink RPM.
fn rpm_bar(view: &TachometerView, palette: &HudPalette) -> impl IntoElement {
    let fill = match view.state {
        ShiftState::Shift | ShiftState::Blink => 1.0,
        _ => view.fill,
    };
    let colour = lit_colour(view, view.fill.min(0.999), palette)
        .unwrap_or_else(|| zone_colour(view.fill, palette));
    let show = !(view.state == ShiftState::Blink && !view.blink_on);
    div()
        .relative()
        .h_3()
        .w_full()
        .rounded_sm()
        .bg(palette.surface_raised)
        .when(show, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .rounded_sm()
                    .w(relative(fill))
                    .bg(colour),
            )
        })
}

fn led_row(view: &TachometerView, count: u32, palette: &HudPalette) -> impl IntoElement {
    div().flex().gap_1().h_3().children((0..count).map(|ix| {
        let at = (ix as f32 + 0.5) / count as f32;
        let lit = lit_colour(view, at, palette);
        div()
            .flex_1()
            .h_full()
            .rounded_sm()
            .bg(lit.unwrap_or(palette.surface_raised))
            .when(lit.is_none(), |this| {
                this.border_1()
                    .border_color(zone_colour(at, palette).opacity(0.4))
            })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_speed_and_fill() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.car.gear = -1;
        snapshot.car.speed = 50.0;
        snapshot.car.shift_fraction = 1.7;
        let view = Tachometer::present(
            &snapshot,
            &TachometerSettings::default(),
            &PresentEnv::default(),
        );
        assert_eq!(view.gear.as_ref(), "R");
        assert_eq!(view.speed.as_ref(), "180");
        assert!((view.fill - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn blink_alternates() {
        let mut snapshot = RaceSnapshot {
            session_time: 0.01,
            ..RaceSnapshot::default()
        };
        let a = Tachometer::present(
            &snapshot,
            &TachometerSettings::default(),
            &PresentEnv::default(),
        );
        snapshot.session_time = 0.01 + 1.0 / (BLINK_HZ * 2.0);
        let b = Tachometer::present(
            &snapshot,
            &TachometerSettings::default(),
            &PresentEnv::default(),
        );
        assert_ne!(a.blink_on, b.blink_on);
    }
}
