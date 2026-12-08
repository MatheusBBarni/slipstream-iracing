//! W5 Input Trace: a scrolling graph of throttle, brake, clutch and steering,
//! with current pedal bars and an ABS marker on the brake trace.
//!
//! Each series is one path (PRD W5: no per-sample elements). Samples come from
//! the snapshot's input history, which the engine fills at the sim rate, so
//! the graph has no gaps even when this view skips frames.

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Styled, Window,
    div, point, px, relative,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::snapshot::{INPUT_HISTORY_S, InputHistory, InputSample};

use crate::palette::{HudPalette, custom_colour};
use crate::parts::canvas;
use crate::parts::panel;
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings, clamp_f32};
use crate::widget::{PresentEnv, Widget};

/// Input trace settings (W5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct InputTraceSettings {
    /// History shown, 3-15 s.
    pub window_seconds: f32,
    pub throttle: bool,
    pub brake: bool,
    pub clutch: bool,
    pub steering: bool,
    pub bars: bool,
    /// Line width in logical pixels.
    pub line_width: f32,
    /// Colours (`#RRGGBB`); empty uses the theme colour.
    pub throttle_colour: String,
    pub brake_colour: String,
    pub clutch_colour: String,
    pub steering_colour: String,
}

impl InputTraceSettings {
    /// The theme palette with this widget's colour overrides.
    fn palette(&self, base: &HudPalette) -> HudPalette {
        let mut palette = *base;
        palette.throttle = custom_colour(&self.throttle_colour, base.throttle);
        palette.brake = custom_colour(&self.brake_colour, base.brake);
        palette.clutch = custom_colour(&self.clutch_colour, base.clutch);
        palette.steering = custom_colour(&self.steering_colour, base.steering);
        palette
    }
}

impl Default for InputTraceSettings {
    fn default() -> Self {
        Self {
            window_seconds: 6.0,
            throttle: true,
            brake: true,
            clutch: false,
            steering: true,
            bars: true,
            line_width: 2.0,
            throttle_colour: String::new(),
            brake_colour: String::new(),
            clutch_colour: String::new(),
            steering_colour: String::new(),
        }
    }
}

impl WidgetSettings for InputTraceSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new(
                "window_seconds",
                "History (s)",
                FieldKind::Number {
                    min: 3.0,
                    max: 15.0,
                    step: 1.0,
                },
            ),
            SettingField::new("throttle", "Throttle", FieldKind::Toggle),
            SettingField::new("brake", "Brake", FieldKind::Toggle),
            SettingField::new("clutch", "Clutch", FieldKind::Toggle),
            SettingField::new("steering", "Steering", FieldKind::Toggle),
            SettingField::new("bars", "Pedal bars", FieldKind::Toggle),
            SettingField::new(
                "line_width",
                "Line width",
                FieldKind::Number {
                    min: 1.0,
                    max: 4.0,
                    step: 0.5,
                },
            ),
            SettingField::new("throttle_colour", "Throttle colour", FieldKind::Colour),
            SettingField::new("brake_colour", "Brake colour", FieldKind::Colour),
            SettingField::new("clutch_colour", "Clutch colour", FieldKind::Colour),
            SettingField::new("steering_colour", "Steering colour", FieldKind::Colour),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_f32(&mut self.window_seconds, 3.0, INPUT_HISTORY_S as f32, 6.0);
        clamp_f32(&mut self.line_width, 1.0, 4.0, 2.0);
    }
}

/// What the input trace shows.
#[derive(Debug, Clone)]
pub struct InputTraceView {
    pub history: Arc<InputHistory>,
    /// Session time of the newest sample, the right edge of the graph.
    pub now: f64,
    pub current: InputSample,
}

impl PartialEq for InputTraceView {
    /// The history only grows at its end, so the newest sample identifies it.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.history, &other.history)
            || (self.now == other.now
                && self.history.samples.len() == other.history.samples.len()
                && self.current == other.current)
    }
}

/// W5.
pub struct InputTrace;

impl Widget for InputTrace {
    type Settings = InputTraceSettings;
    type View = InputTraceView;

    const KIND: WidgetKind = WidgetKind::InputTrace;
    const DEFAULT_HZ: u32 = hz::REALTIME;

    fn present(snapshot: &RaceSnapshot, _: &InputTraceSettings, _: &PresentEnv) -> InputTraceView {
        let current = snapshot.inputs.samples.last().copied().unwrap_or_default();
        InputTraceView {
            history: snapshot.inputs.clone(),
            now: current.session_time,
            current,
        }
    }

    fn render(
        view: &InputTraceView,
        settings: &InputTraceSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let palette = &settings.palette(palette);
        let graph = trace_canvas(view, settings, palette);
        let bars = settings.bars.then(|| {
            div()
                .flex()
                .gap_1()
                .h_full()
                .when(settings.clutch, |this| {
                    this.child(pedal_bar(view.current.clutch, palette.clutch, palette))
                })
                .when(settings.brake, |this| {
                    this.child(pedal_bar(view.current.brake, palette.brake, palette))
                })
                .when(settings.throttle, |this| {
                    this.child(pedal_bar(view.current.throttle, palette.throttle, palette))
                })
        });
        panel(palette)
            .flex()
            .gap_2()
            .p_2()
            .child(div().flex_1().h_full().min_w_0().child(graph))
            .children(bars)
            .into_any_element()
    }
}

fn pedal_bar(value: f32, colour: Hsla, palette: &HudPalette) -> impl IntoElement {
    let value = if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    };
    div()
        .relative()
        .w_3()
        .h_full()
        .rounded_sm()
        .bg(palette.surface_raised)
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .rounded_sm()
                .h(relative(value))
                .bg(colour),
        )
}

/// A trace colour and the sample field it plots.
type Series = (Hsla, fn(&InputSample) -> f32);

/// One stroke per series, drawn on a canvas.
fn trace_canvas(
    view: &InputTraceView,
    settings: &InputTraceSettings,
    palette: &HudPalette,
) -> impl IntoElement {
    let history = view.history.clone();
    let now = view.now;
    let window_s = f64::from(settings.window_seconds);
    let width = px(settings.line_width);
    let mut series: Vec<Series> = Vec::with_capacity(4);
    if settings.steering {
        series.push((palette.steering.opacity(0.7), |s| 0.5 + s.steering * 0.5));
    }
    if settings.clutch {
        series.push((palette.clutch, |s| s.clutch));
    }
    if settings.throttle {
        series.push((palette.throttle, |s| s.throttle));
    }
    if settings.brake {
        series.push((palette.brake, |s| s.brake));
    }
    let grid = palette.border;
    let abs = palette.abs;
    let show_abs = settings.brake;

    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let samples = visible(&history.samples, now, window_s);
            // Mid line as a reference for the steering trace.
            if let Some(path) = line(bounds, &[(0.0, 0.5), (1.0, 0.5)], px(1.0)) {
                window.paint_path(path, grid);
            }
            if samples.len() < 2 {
                return;
            }
            let x_of = |t: f64| ((t - (now - window_s)) / window_s) as f32;
            for (colour, value) in &series {
                let points: Vec<(f32, f32)> = samples
                    .iter()
                    .map(|s| (x_of(s.session_time), sanitise(value(s))))
                    .collect();
                if let Some(path) = line(bounds, &points, width) {
                    window.paint_path(path, *colour);
                }
            }
            if show_abs {
                // ABS: one path of short segments along the brake trace.
                let mut builder = PathBuilder::stroke(width * 2.0);
                let mut any = false;
                for pair in samples.windows(2) {
                    if pair[0].abs_active && pair[1].abs_active {
                        builder.move_to(to_point(
                            bounds,
                            x_of(pair[0].session_time),
                            sanitise(pair[0].brake),
                        ));
                        builder.line_to(to_point(
                            bounds,
                            x_of(pair[1].session_time),
                            sanitise(pair[1].brake),
                        ));
                        any = true;
                    }
                }
                if any && let Ok(path) = builder.build() {
                    window.paint_path(path, abs);
                }
            }
        },
    )
    .size_full()
}

fn sanitise(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The samples inside the window, by binary search on time.
fn visible(samples: &[InputSample], now: f64, window_s: f64) -> &[InputSample] {
    let start = samples.partition_point(|s| s.session_time < now - window_s);
    samples.get(start..).unwrap_or_default()
}

fn to_point(bounds: Bounds<Pixels>, x: f32, y: f32) -> gpui_kit::Point<Pixels> {
    point(
        bounds.origin.x + bounds.size.width * x.clamp(0.0, 1.0),
        bounds.origin.y + bounds.size.height * (1.0 - y),
    )
}

/// A polyline through normalised points (`x` 0..1 left to right, `y` 0..1
/// bottom to top) inside `bounds`.
pub(crate) fn line(
    bounds: Bounds<Pixels>,
    points: &[(f32, f32)],
    width: Pixels,
) -> Option<gpui_kit::Path> {
    let (first, rest) = points.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mut builder = PathBuilder::stroke(width);
    builder.move_to(to_point(bounds, first.0, first.1));
    for (x, y) in rest {
        builder.line_to(to_point(bounds, *x, *y));
    }
    builder.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t: f64) -> InputSample {
        InputSample {
            session_time: t,
            throttle: 0.5,
            ..InputSample::default()
        }
    }

    #[test]
    fn visible_window_is_a_suffix() {
        let samples: Vec<_> = (0..600).map(|i| sample(f64::from(i) / 60.0)).collect();
        let now = samples.last().map_or(0.0, |s| s.session_time);
        let shown = visible(&samples, now, 3.0);
        assert_eq!(shown.len(), 181);
        assert!(shown[0].session_time >= now - 3.0);
    }

    #[test]
    fn view_changes_with_new_samples() {
        let mut snapshot = RaceSnapshot {
            inputs: Arc::new(InputHistory {
                samples: vec![sample(1.0), sample(1.1)],
            }),
            ..RaceSnapshot::default()
        };
        let a = InputTrace::present(
            &snapshot,
            &InputTraceSettings::default(),
            &PresentEnv::default(),
        );
        let b = InputTrace::present(
            &snapshot,
            &InputTraceSettings::default(),
            &PresentEnv::default(),
        );
        assert_eq!(a, b);
        snapshot.inputs = Arc::new(InputHistory {
            samples: vec![sample(1.0), sample(1.1), sample(1.2)],
        });
        let c = InputTrace::present(
            &snapshot,
            &InputTraceSettings::default(),
            &PresentEnv::default(),
        );
        assert_ne!(a, c);
    }
}
