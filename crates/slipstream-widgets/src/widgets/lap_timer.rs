//! W1 Lap Timer: current lap, live delta, best (purple when session best),
//! last, predicted, stint time and lap counters.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, Window,
    div, relative,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;
use slipstream_model::snapshot::DeltaReference;

use crate::palette::HudPalette;
use crate::parts::{caption, delta_colour, figure, panel, stat};
use crate::rate::hz;
use crate::settings::{ChoiceOption, FieldKind, SettingField, WidgetSettings, clamp_u32};
use crate::widget::{PresentEnv, Widget};

/// Lap timer settings (W1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct LapTimerSettings {
    /// `personal_best`, `session_best`, `last_lap` or `optimal`.
    pub reference: String,
    pub show_best: bool,
    pub show_last: bool,
    pub show_predicted: bool,
    pub show_stint: bool,
    pub show_laps: bool,
    pub delta_bar: bool,
    /// Decimals on lap times: 2 or 3.
    pub decimals: u32,
}

impl Default for LapTimerSettings {
    fn default() -> Self {
        Self {
            reference: "personal_best".into(),
            show_best: true,
            show_last: true,
            show_predicted: true,
            show_stint: true,
            show_laps: true,
            delta_bar: true,
            decimals: 3,
        }
    }
}

const REFERENCES: &[ChoiceOption] = &[
    ChoiceOption::new("personal_best", "Personal best"),
    ChoiceOption::new("session_best", "Session best"),
    ChoiceOption::new("last_lap", "Last lap"),
    ChoiceOption::new("optimal", "Optimal"),
];

impl LapTimerSettings {
    fn reference(&self) -> DeltaReference {
        match self.reference.as_str() {
            "session_best" => DeltaReference::SessionBest,
            "last_lap" => DeltaReference::LastLap,
            "optimal" => DeltaReference::Optimal,
            _ => DeltaReference::PersonalBest,
        }
    }
}

impl WidgetSettings for LapTimerSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new(
                "reference",
                "Delta reference",
                FieldKind::Choice(REFERENCES),
            ),
            SettingField::new("delta_bar", "Delta bar", FieldKind::Toggle),
            SettingField::new("show_best", "Best lap", FieldKind::Toggle),
            SettingField::new("show_last", "Last lap", FieldKind::Toggle),
            SettingField::new("show_predicted", "Predicted lap", FieldKind::Toggle),
            SettingField::new("show_stint", "Stint time", FieldKind::Toggle),
            SettingField::new("show_laps", "Lap counters", FieldKind::Toggle),
            SettingField::new(
                "decimals",
                "Decimals",
                FieldKind::Integer {
                    min: 2,
                    max: 3,
                    step: 1,
                },
            ),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_u32(&mut self.decimals, 2, 3);
    }
}

/// What the lap timer shows.
#[derive(Debug, Clone, PartialEq)]
pub struct LapTimerView {
    pub current: SharedString,
    pub delta: SharedString,
    pub delta_value: Option<f32>,
    /// False while the SDK reports the delta invalid: the value is frozen.
    pub delta_live: bool,
    /// −1..1 for the delta bar (±2 s full scale).
    pub delta_fraction: f32,
    pub best: SharedString,
    pub best_is_session_best: bool,
    pub last: SharedString,
    pub predicted: SharedString,
    pub stint: SharedString,
    pub laps: SharedString,
    pub stint_laps: SharedString,
    pub reference_label: &'static str,
}

/// Full scale of the delta bar in seconds.
const DELTA_BAR_RANGE_S: f32 = 2.0;

/// W1.
pub struct LapTimer;

impl Widget for LapTimer {
    type Settings = LapTimerSettings;
    type View = LapTimerView;

    const KIND: WidgetKind = WidgetKind::LapTimer;
    // The current lap time ticks; tenths of a second need ~20 Hz.
    const DEFAULT_HZ: u32 = hz::RELATIVE;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &LapTimerSettings,
        _: &PresentEnv,
    ) -> LapTimerView {
        let lap = &snapshot.lap;
        let decimals = settings.decimals as usize;
        let reference = settings.reference();
        let delta = lap.delta(reference);
        let delta_value = delta.delta;
        LapTimerView {
            current: format::lap_time(Some(lap.current), decimals).into(),
            delta: format::delta(delta_value, decimals.min(3)).into(),
            delta_value,
            delta_live: delta.is_live,
            delta_fraction: delta_value.map_or(0.0, |d| (d / DELTA_BAR_RANGE_S).clamp(-1.0, 1.0)),
            best: format::lap_time(lap.best, decimals).into(),
            best_is_session_best: lap.best_is_session_best,
            last: format::lap_time(lap.last, decimals).into(),
            predicted: format::lap_time(delta.predicted, decimals).into(),
            stint: format::clock(Some(f64::from(lap.stint_time))).into(),
            laps: lap.laps_completed.max(0).to_string().into(),
            stint_laps: lap.stint_laps.max(0).to_string().into(),
            reference_label: match reference {
                DeltaReference::PersonalBest => "vs best",
                DeltaReference::SessionBest => "vs session",
                DeltaReference::LastLap => "vs last",
                DeltaReference::Optimal => "vs optimal",
            },
        }
    }

    fn render(
        view: &LapTimerView,
        settings: &LapTimerSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let delta_colour = delta_colour(view.delta_value, palette);
        let best_colour = view.best_is_session_best.then_some(palette.session_best);

        let headline = div()
            .flex()
            .items_end()
            .justify_between()
            .gap_3()
            .child(
                figure(view.current.clone())
                    .text_3xl()
                    .font_weight(FontWeight::BOLD),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(
                        figure(view.delta.clone())
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .text_color(delta_colour)
                            // A frozen delta stays visible but reads as stale.
                            .when(!view.delta_live, |this| this.opacity(0.6)),
                    )
                    .child(caption(view.reference_label, palette)),
            );

        let mut rows = div().flex().gap_3().flex_wrap();
        if settings.show_best {
            rows = rows.child(stat(
                if view.best_is_session_best {
                    "Best (session)"
                } else {
                    "Best"
                },
                view.best.clone(),
                best_colour,
                palette,
            ));
        }
        if settings.show_last {
            rows = rows.child(stat("Last", view.last.clone(), None, palette));
        }
        if settings.show_predicted {
            rows = rows.child(stat("Predicted", view.predicted.clone(), None, palette));
        }
        if settings.show_stint {
            rows = rows.child(stat("Stint", view.stint.clone(), None, palette));
        }
        if settings.show_laps {
            rows = rows.child(stat(
                "Laps / stint",
                SharedString::from(format!("{} / {}", view.laps, view.stint_laps)),
                None,
                palette,
            ));
        }

        panel(palette)
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .child(headline)
            .when(settings.delta_bar, |this| {
                this.child(delta_bar(view.delta_fraction, delta_colour, palette))
            })
            .child(rows)
            .into_any_element()
    }
}

/// A centred bar: left half fills for a gain, right half for a loss.
pub(crate) fn delta_bar(fraction: f32, colour: Hsla, palette: &HudPalette) -> impl IntoElement {
    let half = fraction.abs().clamp(0.0, 1.0) * 0.5;
    let fill = div()
        .absolute()
        .top_0()
        .bottom_0()
        .bg(colour)
        .w(relative(half));
    let fill = if fraction < 0.0 {
        fill.right(relative(0.5))
    } else {
        fill.left(relative(0.5))
    };
    div()
        .relative()
        .h_1()
        .w_full()
        .rounded_sm()
        .bg(palette.surface_raised)
        .child(fill)
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(0.5))
                .w_px()
                .bg(palette.muted_foreground),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predicted_and_delta_follow_the_reference() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.lap.personal_best.delta = Some(-0.25);
        snapshot.lap.personal_best.predicted = Some(89.75);
        snapshot.lap.personal_best.is_live = true;
        snapshot.lap.last_lap_delta.delta = Some(0.5);
        let mut settings = LapTimerSettings::default();
        let env = PresentEnv::default();

        let view = LapTimer::present(&snapshot, &settings, &env);
        assert_eq!(view.delta.as_ref(), "-0.250");
        assert_eq!(view.predicted.as_ref(), "1:29.750");
        assert!(view.delta_fraction < 0.0);

        settings.reference = "last_lap".into();
        let view = LapTimer::present(&snapshot, &settings, &env);
        assert_eq!(view.delta.as_ref(), "+0.500");
        assert_eq!(view.predicted.as_ref(), "--");
    }

    #[test]
    fn missing_values_render_as_dashes() {
        let view = LapTimer::present(
            &RaceSnapshot::default(),
            &LapTimerSettings::default(),
            &PresentEnv::default(),
        );
        assert_eq!(view.best.as_ref(), "--");
        assert_eq!(view.delta.as_ref(), "--");
    }
}
