//! W8 Fuel Calculator: level, consumption, laps and time left, fuel to
//! finish and to add, pit window and the per-lap history graph.
//!
//! The fuel model (averaging, clean-lap exclusion, margin, tank clamp) runs in
//! `slipstream-model`; its settings are engine settings, not view settings.
//! This view only formats the result.

use std::sync::Arc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled, Window, div, relative,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;

use crate::palette::HudPalette;
use crate::parts::{caption, panel, stat};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings, clamp_u32};
use crate::widget::{PresentEnv, Widget};

/// Fuel calculator view settings (W8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct FuelSettings {
    pub show_history: bool,
    /// Laps shown in the history graph.
    pub history_laps: u32,
    /// Warn when fewer laps of fuel remain than this.
    pub warn_laps: u32,
}

impl Default for FuelSettings {
    fn default() -> Self {
        Self {
            show_history: true,
            history_laps: 12,
            warn_laps: 2,
        }
    }
}

impl WidgetSettings for FuelSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("show_history", "Per-lap history", FieldKind::Toggle),
            SettingField::new(
                "history_laps",
                "Laps in history",
                FieldKind::Integer {
                    min: 3,
                    max: 30,
                    step: 1,
                },
            ),
            SettingField::new(
                "warn_laps",
                "Warn below laps of fuel",
                FieldKind::Integer {
                    min: 0,
                    max: 10,
                    step: 1,
                },
            )
            .with_help("Averaging, exclusions and the safety margin are under Settings > Fuel."),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_u32(&mut self.history_laps, 3, 30);
        clamp_u32(&mut self.warn_laps, 0, 10);
    }
}

/// One bar of the history graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HistoryBar {
    pub lap: i32,
    /// 0..1 of the tallest bar.
    pub height: f32,
    pub clean: bool,
}

/// What the fuel calculator shows.
#[derive(Debug, Clone, PartialEq)]
pub struct FuelView {
    pub level: SharedString,
    pub per_lap: SharedString,
    pub per_lap_is_estimate: bool,
    pub last_lap: SharedString,
    pub laps_left: SharedString,
    pub time_left: SharedString,
    pub to_finish: SharedString,
    pub to_add: SharedString,
    pub laps_to_finish: SharedString,
    pub window: SharedString,
    pub low: bool,
    pub level_fraction: Option<f32>,
    pub history: Arc<Vec<HistoryBar>>,
}

/// W8.
pub struct FuelCalculator;

impl Widget for FuelCalculator {
    type Settings = FuelSettings;
    type View = FuelView;

    const KIND: WidgetKind = WidgetKind::FuelCalculator;
    const DEFAULT_HZ: u32 = hz::FUEL;

    fn present(snapshot: &RaceSnapshot, settings: &FuelSettings, env: &PresentEnv) -> FuelView {
        let fuel = &snapshot.fuel;
        let units = env.units;
        let volume = |litres: Option<f32>, decimals: usize| match litres {
            Some(l) if l.is_finite() => {
                format!("{:.decimals$} {}", units.fuel(l), units.fuel_label())
            }
            _ => format::MISSING.to_owned(),
        };
        let history: Vec<HistoryBar> = {
            let take = settings.history_laps as usize;
            let laps = &fuel.history[fuel.history.len().saturating_sub(take)..];
            let max = laps
                .iter()
                .map(|lap| lap.used)
                .filter(|u| u.is_finite())
                .fold(0.0_f32, f32::max);
            laps.iter()
                .map(|lap| HistoryBar {
                    lap: lap.lap,
                    height: if max > 0.0 && lap.used.is_finite() {
                        (lap.used / max).clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                    clean: lap.clean,
                })
                .collect()
        };
        FuelView {
            level: volume(fuel.level, 1).into(),
            per_lap: volume(fuel.per_lap, 2).into(),
            per_lap_is_estimate: fuel.per_lap_is_estimate,
            last_lap: volume(fuel.last_lap_used, 2).into(),
            laps_left: format::number(fuel.laps_left, 1).into(),
            time_left: format::duration_short(fuel.time_left).into(),
            to_finish: volume(fuel.fuel_to_finish, 1).into(),
            to_add: volume(fuel.fuel_to_add, 1).into(),
            laps_to_finish: format::number(fuel.laps_to_finish, 1).into(),
            window: match fuel.pit_window {
                Some((open, close)) => format!("Lap {open}-{close}"),
                None => format::MISSING.to_owned(),
            }
            .into(),
            low: fuel
                .laps_left
                .is_some_and(|laps| laps < settings.warn_laps as f32),
            level_fraction: fuel
                .level_pct
                .filter(|p| p.is_finite())
                .map(|p| p.clamp(0.0, 1.0)),
            history: Arc::new(history),
        }
    }

    fn render(
        view: &FuelView,
        settings: &FuelSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let warn = view.low.then_some(palette.warning);
        let grid = |cells: Vec<gpui_kit::Div>| div().flex().gap_3().children(cells);
        panel(palette)
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .when(view.low, |this| {
                this.border_1().border_color(palette.warning)
            })
            .child(grid(vec![
                stat("Fuel", view.level.clone(), None, palette),
                stat(
                    if view.per_lap_is_estimate {
                        "Per lap (est.)"
                    } else {
                        "Per lap"
                    },
                    view.per_lap.clone(),
                    None,
                    palette,
                ),
                stat("Last lap", view.last_lap.clone(), None, palette),
            ]))
            .child(grid(vec![
                stat(
                    if view.low {
                        "Laps left (low)"
                    } else {
                        "Laps left"
                    },
                    view.laps_left.clone(),
                    warn,
                    palette,
                ),
                stat("Time left", view.time_left.clone(), warn, palette),
                stat("Laps to go", view.laps_to_finish.clone(), None, palette),
            ]))
            .child(grid(vec![
                stat("To finish", view.to_finish.clone(), None, palette),
                stat("To add", view.to_add.clone(), Some(palette.accent), palette),
                stat("Pit window", view.window.clone(), None, palette),
            ]))
            .when_some(view.level_fraction, |this, level| {
                this.child(
                    div()
                        .relative()
                        .h_1()
                        .w_full()
                        .rounded_sm()
                        .bg(palette.surface_raised)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .rounded_sm()
                                .w(relative(level))
                                .bg(if view.low {
                                    palette.warning
                                } else {
                                    palette.foreground
                                }),
                        ),
                )
            })
            .when(settings.show_history && !view.history.is_empty(), |this| {
                this.child(caption("Used per lap", palette)).child(
                    div()
                        .flex()
                        .items_end()
                        .gap_1()
                        .h_10()
                        .children(view.history.iter().map(|bar| {
                            // Excluded laps are hollow: shape, not only colour.
                            div()
                                .id(("fuel-lap", bar.lap as u32 as usize))
                                .flex_1()
                                .rounded_sm()
                                .h(relative(bar.height.max(0.05)))
                                .when(bar.clean, |this| this.bg(palette.muted_foreground))
                                .when(!bar.clean, |this| {
                                    this.border_1().border_color(palette.muted_foreground)
                                })
                        })),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::format::Units;
    use slipstream_model::snapshot::FuelLap;

    #[test]
    fn formats_in_the_chosen_units_and_flags_low_fuel() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.fuel.level = Some(10.0);
        snapshot.fuel.per_lap = Some(2.5);
        snapshot.fuel.laps_left = Some(1.5);
        snapshot.fuel.pit_window = Some((12, 18));
        snapshot.fuel.history = Arc::from(vec![
            FuelLap {
                lap: 1,
                used: 2.0,
                time: 90.0,
                clean: true,
            },
            FuelLap {
                lap: 2,
                used: 4.0,
                time: 120.0,
                clean: false,
            },
        ]);
        let view = FuelCalculator::present(
            &snapshot,
            &FuelSettings::default(),
            &PresentEnv::new(Units::METRIC),
        );
        assert_eq!(view.level.as_ref(), "10.0 L");
        assert_eq!(view.window.as_ref(), "Lap 12-18");
        assert!(view.low);
        assert_eq!(view.history.len(), 2);
        assert!((view.history[1].height - 1.0).abs() < f32::EPSILON);

        let imperial = FuelCalculator::present(
            &snapshot,
            &FuelSettings::default(),
            &PresentEnv::new(Units::IMPERIAL),
        );
        assert_ne!(imperial.level, view.level);
    }
}
