//! W13 Weather and Wind: temperatures, humidity, precipitation, track
//! wetness, and wind speed with a compass relative to the car's heading.

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, PathBuilder, SharedString, Styled, Window, div,
    point, px,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;

use crate::palette::HudPalette;
use crate::parts::canvas;
use crate::parts::{caption, panel, stat};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

/// Weather settings (W13).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct WeatherSettings {
    pub show_compass: bool,
    /// Wind relative to the car (on) or to north (off).
    pub relative_to_car: bool,
}

impl Default for WeatherSettings {
    fn default() -> Self {
        Self {
            show_compass: true,
            relative_to_car: true,
        }
    }
}

impl WidgetSettings for WeatherSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("show_compass", "Wind compass", FieldKind::Toggle),
            SettingField::new(
                "relative_to_car",
                "Wind relative to the car",
                FieldKind::Toggle,
            )
            .with_help("Off points the compass at north."),
        ];
        FIELDS
    }
}

/// What the weather widget shows.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherView {
    pub air: SharedString,
    pub track: SharedString,
    pub humidity: SharedString,
    pub rain: SharedString,
    pub wetness: SharedString,
    pub wind: SharedString,
    /// Radians the arrow points to (0 = up), where the wind blows *to*.
    pub wind_angle: Option<f32>,
}

/// W13.
pub struct Weather;

impl Widget for Weather {
    type Settings = WeatherSettings;
    type View = WeatherView;

    const KIND: WidgetKind = WidgetKind::Weather;
    const DEFAULT_HZ: u32 = hz::SLOW;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &WeatherSettings,
        env: &PresentEnv,
    ) -> WeatherView {
        let weather = &snapshot.weather;
        let units = env.units;
        let temp = |t: Option<f32>| {
            t.map_or_else(
                || format::MISSING.to_owned(),
                |t| format!("{:.0}{}", units.temp(t), units.temp_label()),
            )
        };
        let percent = |v: Option<f32>| {
            v.filter(|v| v.is_finite()).map_or_else(
                || format::MISSING.to_owned(),
                |v| format!("{:.0}%", v * 100.0),
            )
        };
        let direction = if settings.relative_to_car {
            weather.wind_relative
        } else {
            weather.wind_dir
        };
        WeatherView {
            air: temp(weather.air_temp).into(),
            track: temp(weather.track_temp).into(),
            humidity: percent(weather.humidity).into(),
            rain: percent(weather.precipitation).into(),
            wetness: weather.wetness.label().into(),
            wind: weather
                .wind_speed
                .filter(|v| v.is_finite())
                .map_or_else(
                    || format::MISSING.to_owned(),
                    |v| format!("{:.0} {}", units.speed(v), units.speed_label()),
                )
                .into(),
            // The SDK direction is where the wind comes from; the arrow shows
            // where it goes.
            wind_angle: direction
                .filter(|d| d.is_finite())
                .map(|d| (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)),
        }
    }

    fn render(
        view: &WeatherView,
        settings: &WeatherSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let stats = div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(stat("Air", view.air.clone(), None, palette))
                    .child(stat("Track", view.track.clone(), None, palette)),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(stat("Humidity", view.humidity.clone(), None, palette))
                    .child(stat("Rain", view.rain.clone(), None, palette)),
            )
            .child(stat("Track state", view.wetness.clone(), None, palette));

        let compass = settings.show_compass.then(|| {
            let angle = view.wind_angle;
            let ring = palette.border;
            let arrow = palette.info;
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let centre = bounds.center();
                            let radius = bounds.size.width.min(bounds.size.height) * 0.45;
                            let mut circle = PathBuilder::stroke(px(1.5));
                            circle.move_to(point(centre.x + radius, centre.y));
                            for step in 1..=48 {
                                let t = step as f32 / 48.0 * std::f32::consts::TAU;
                                circle.line_to(point(
                                    centre.x + radius * t.cos(),
                                    centre.y + radius * t.sin(),
                                ));
                            }
                            if let Ok(path) = circle.build() {
                                window.paint_path(path, ring);
                            }
                            let Some(angle) = angle else { return };
                            // Arrow: tip at the angle, tail opposite (0 = up).
                            let (sin, cos) = angle.sin_cos();
                            let at = |r: f32, side: f32| {
                                point(
                                    centre.x + radius * (r * sin + side * cos),
                                    centre.y - radius * (r * cos - side * sin),
                                )
                            };
                            let mut head = PathBuilder::fill();
                            head.move_to(at(0.85, 0.0));
                            head.line_to(at(0.2, 0.35));
                            head.line_to(at(0.2, -0.35));
                            head.close();
                            if let Ok(path) = head.build() {
                                window.paint_path(path, arrow);
                            }
                            let mut tail = PathBuilder::stroke(px(2.0));
                            tail.move_to(at(0.3, 0.0));
                            tail.line_to(at(-0.75, 0.0));
                            if let Ok(path) = tail.build() {
                                window.paint_path(path, arrow);
                            }
                        },
                    )
                    .size_16(),
                )
                .child(caption(format!("Wind {}", view.wind), palette))
        });

        panel(palette)
            .flex()
            .gap_3()
            .p_3()
            .child(stats)
            .children(compass)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_arrow_points_downwind() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.weather.wind_relative = Some(0.0);
        snapshot.weather.wind_speed = Some(5.0);
        let view = Weather::present(
            &snapshot,
            &WeatherSettings::default(),
            &PresentEnv::default(),
        );
        let angle = view.wind_angle.unwrap_or_default();
        assert!((angle - std::f32::consts::PI).abs() < 1e-5);
        assert_eq!(view.wind.as_ref(), "18 km/h");
    }
}
