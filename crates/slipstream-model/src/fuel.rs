//! Fuel model (W8), PRD "Data model → Fuel model".
//!
//! At each lap crossing the model records fuel used and lap time. A lap is
//! excluded from the average when it touched pit road, ran under caution,
//! went off track (configurable), included a tow or reset (fuel went up or
//! the lap distance jumped), or was not observed from its start.
//!
//! Laps to finish: in a lap race, `SessionLapsRemainEx` is taken as the laps
//! left including the one in progress, so the distance left is
//! `laps_remain − lap_fraction`. In a timed race the player crosses the line
//! `n = ceil(time_remain / avg_lap + lap_fraction)` more times, so the
//! distance left is `n − lap_fraction`.

use std::sync::Arc;

use crate::relative::wrap_lap_fraction;
use crate::snapshot::{FuelLap, FuelState};

/// User settings of the fuel calculator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FuelSettings {
    /// Average over the last N clean laps (default 5).
    pub average_laps: usize,
    /// Safety margin in laps (default 1).
    pub margin_laps: f32,
    pub exclude_caution: bool,
    pub exclude_off_track: bool,
}

impl Default for FuelSettings {
    fn default() -> Self {
        Self {
            average_laps: 5,
            margin_laps: 1.0,
            exclude_caution: true,
            exclude_off_track: true,
        }
    }
}

/// Per-frame inputs to the fuel model.
#[derive(Debug, Clone, Copy, Default)]
pub struct FuelInput {
    pub session_time: f64,
    pub lap_completed: i32,
    pub lap_dist_pct: f32,
    /// Litres.
    pub fuel_level: Option<f32>,
    pub fuel_level_pct: Option<f32>,
    /// kg/h, as the SDK publishes it.
    pub fuel_use_per_hour: Option<f32>,
    pub on_pit_road: bool,
    pub off_track: bool,
    pub caution: bool,
    /// `LapLastLapTime`, used for the lap time when valid.
    pub last_lap_time: Option<f32>,
    pub laps_remain: Option<i32>,
    pub time_remain: Option<f64>,
    pub est_lap_time: f32,
    pub tank_capacity: Option<f32>,
    pub kg_per_litre: f32,
}

const MAX_HISTORY: usize = 256;
/// More than 5% of a lap in one frame cannot be driving: a tow or a reset.
const JUMP_THRESHOLD: f32 = 0.05;
/// iRacing publishes 32767 laps for sessions without a lap limit.
const UNLIMITED_LAPS: i32 = 32_000;

#[derive(Debug, Clone, Copy)]
struct LapStart {
    lap_completed: i32,
    fuel: f32,
    session_time: f64,
}

#[derive(Debug, Clone, Default)]
pub struct FuelModel {
    lap_start: Option<LapStart>,
    touched_pit: bool,
    caution: bool,
    off_track: bool,
    invalid: bool,
    last_fuel: Option<f32>,
    last_pct: Option<f32>,
    history: Vec<FuelLap>,
    history_arc: Arc<[FuelLap]>,
}

impl FuelModel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Marks the current lap invalid (tow, reset or replay seek).
    pub fn invalidate_lap(&mut self) {
        self.invalid = true;
    }

    /// Feeds one frame. Returns true when a lap was recorded.
    pub fn update(&mut self, input: &FuelInput, settings: &FuelSettings) -> (FuelState, bool) {
        let mut recorded = false;

        // Tow / reset detection: fuel going up off pit road, or a distance jump.
        if let (Some(fuel), Some(last)) = (input.fuel_level, self.last_fuel)
            && fuel > last + 0.05
        {
            self.invalid = true;
        }
        if let Some(last_pct) = self.last_pct
            && input.lap_dist_pct >= 0.0
            && wrap_lap_fraction(input.lap_dist_pct - last_pct).abs() > JUMP_THRESHOLD
        {
            self.invalid = true;
        }
        self.last_fuel = input.fuel_level;
        self.last_pct = (input.lap_dist_pct >= 0.0).then_some(input.lap_dist_pct);

        self.touched_pit |= input.on_pit_road;
        self.caution |= input.caution;
        self.off_track |= input.off_track;

        match (self.lap_start, input.fuel_level) {
            (Some(start), Some(fuel)) if input.lap_completed == start.lap_completed + 1 => {
                let time = input
                    .last_lap_time
                    .filter(|t| *t > 0.0)
                    .unwrap_or((input.session_time - start.session_time) as f32);
                let used = start.fuel - fuel;
                let clean = !self.touched_pit
                    && !self.invalid
                    && !(settings.exclude_caution && self.caution)
                    && !(settings.exclude_off_track && self.off_track)
                    && used > 0.0
                    && time > 0.0;
                self.push_lap(FuelLap {
                    lap: input.lap_completed,
                    used,
                    time,
                    clean,
                });
                recorded = true;
                self.start_lap(input, fuel);
            }
            (Some(start), Some(fuel)) if input.lap_completed != start.lap_completed => {
                // Skipped or rewound laps: the lap in progress is unusable.
                self.start_lap(input, fuel);
                self.invalid = true;
            }
            (None, Some(fuel)) => {
                self.start_lap(input, fuel);
                // The first lap was not observed from its start.
                self.invalid = true;
            }
            _ => {}
        }

        (self.state(input, settings), recorded)
    }

    fn start_lap(&mut self, input: &FuelInput, fuel: f32) {
        self.lap_start = Some(LapStart {
            lap_completed: input.lap_completed,
            fuel,
            session_time: input.session_time,
        });
        self.touched_pit = input.on_pit_road;
        self.caution = input.caution;
        self.off_track = input.off_track;
        self.invalid = false;
    }

    fn push_lap(&mut self, lap: FuelLap) {
        if self.history.len() >= MAX_HISTORY {
            self.history.remove(0);
        }
        self.history.push(lap);
        self.history_arc = self.history.as_slice().into();
    }

    fn state(&self, input: &FuelInput, settings: &FuelSettings) -> FuelState {
        let n = settings.average_laps.max(1);
        let clean: Vec<&FuelLap> = self
            .history
            .iter()
            .rev()
            .filter(|l| l.clean)
            .take(n)
            .collect();
        let clean_count = self.history.iter().filter(|l| l.clean).count();

        let avg_lap_time = if clean.is_empty() {
            (input.est_lap_time > 0.0).then_some(input.est_lap_time)
        } else {
            Some(clean.iter().map(|l| l.time).sum::<f32>() / clean.len() as f32)
        };

        let (per_lap, estimate) = if clean.is_empty() {
            let litres_per_hour = input
                .fuel_use_per_hour
                .filter(|v| *v > 0.0)
                .map(|kg_h| kg_h / input.kg_per_litre.max(0.1));
            let est = match (litres_per_hour, avg_lap_time) {
                (Some(lph), Some(t)) => Some(lph * t / 3600.0),
                _ => None,
            };
            (est, true)
        } else {
            (
                Some(clean.iter().map(|l| l.used).sum::<f32>() / clean.len() as f32),
                false,
            )
        };
        let per_lap = per_lap.filter(|v| v.is_finite() && *v > 0.0);

        let level = input.fuel_level.filter(|v| v.is_finite());
        let laps_left = match (level, per_lap) {
            (Some(l), Some(p)) => Some(l / p),
            _ => None,
        };
        let time_left = match (laps_left, avg_lap_time) {
            (Some(l), Some(t)) => Some(l * t),
            _ => None,
        };

        let pct = input.lap_dist_pct.clamp(0.0, 1.0);
        let laps_to_finish = match (input.laps_remain, input.time_remain, avg_lap_time) {
            (Some(laps), _, _) if (0..UNLIMITED_LAPS).contains(&laps) => {
                Some((laps as f32 - pct).max(0.0))
            }
            (_, Some(t), Some(avg)) if t >= 0.0 && avg > 0.0 && t < 86_400.0 * 2.0 => {
                let crossings = (t as f32 / avg + pct).ceil();
                Some((crossings - pct).max(0.0))
            }
            _ => None,
        };

        let fuel_to_finish = match (laps_to_finish, per_lap) {
            (Some(d), Some(p)) => Some(d * p),
            _ => None,
        };
        let fuel_to_add = match (laps_to_finish, per_lap, level) {
            (Some(d), Some(p), Some(l)) => Some(fuel_to_add(
                d,
                settings.margin_laps,
                p,
                l,
                input.tank_capacity,
            )),
            _ => None,
        };

        let pit_window = match (
            laps_to_finish,
            per_lap,
            level,
            input.tank_capacity,
            fuel_to_add,
        ) {
            (Some(d), Some(p), Some(l), Some(cap), Some(add)) if add > 0.0 => {
                let open = (d + settings.margin_laps - cap / p).ceil().max(0.0) as i32;
                let close = (l / p).floor() as i32;
                (open <= close)
                    .then_some((input.lap_completed + 1 + open, input.lap_completed + close))
            }
            _ => None,
        };

        FuelState {
            level,
            level_pct: input.fuel_level_pct,
            tank_capacity: input.tank_capacity,
            per_lap,
            per_lap_is_estimate: estimate && per_lap.is_some(),
            last_lap_used: self.history.last().map(|l| l.used),
            laps_left,
            time_left,
            avg_lap_time,
            laps_to_finish,
            fuel_to_finish,
            fuel_to_add,
            pit_window,
            clean_laps: clean_count,
            history: self.history_arc.clone(),
        }
    }
}

/// `clamp((laps + margin) × per_lap − level, 0, capacity − level)`.
pub fn fuel_to_add(laps: f32, margin: f32, per_lap: f32, level: f32, capacity: Option<f32>) -> f32 {
    let need = (laps + margin.max(0.0)) * per_lap - level;
    let room = capacity.map_or(f32::INFINITY, |c| (c - level).max(0.0));
    need.clamp(0.0, room)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn base() -> FuelInput {
        FuelInput {
            est_lap_time: 100.0,
            tank_capacity: Some(45.0),
            kg_per_litre: 0.75,
            laps_remain: Some(20),
            ..FuelInput::default()
        }
    }

    /// Drives `laps` laps of 100 s using `per_lap` litres each, 60 frames
    /// per lap, and returns the final state.
    fn drive(
        model: &mut FuelModel,
        laps: i32,
        per_lap: f32,
        start_fuel: f32,
        settings: &FuelSettings,
    ) -> FuelState {
        let mut state = FuelState::default();
        let frames = 60;
        for lap in 0..laps {
            for f in 0..frames {
                let pct = f as f32 / frames as f32;
                let mut input = base();
                input.lap_completed = lap;
                input.lap_dist_pct = pct;
                input.session_time = f64::from(lap) * 100.0 + f64::from(pct) * 100.0;
                input.fuel_level = Some(start_fuel - per_lap * (lap as f32 + pct));
                input.laps_remain = Some(20 - lap);
                state = model.update(&input, settings).0;
            }
        }
        state
    }

    #[test]
    fn first_lap_is_never_clean_and_average_converges() {
        let mut model = FuelModel::default();
        let settings = FuelSettings::default();
        let state = drive(&mut model, 6, 2.0, 40.0, &settings);
        assert_eq!(state.clean_laps, 4); // lap 0 unobserved start, 4 full laps recorded clean
        let per_lap = state.per_lap.unwrap();
        assert!((per_lap - 2.0).abs() < 0.05, "per_lap {per_lap}");
        assert!(!state.per_lap_is_estimate);
        let laps_left = state.laps_left.unwrap();
        let fuel = state.level.unwrap();
        assert!((laps_left - fuel / 2.0).abs() < 0.1);
    }

    #[test]
    fn falls_back_to_fuel_use_per_hour() {
        let mut model = FuelModel::default();
        let mut input = base();
        input.fuel_level = Some(30.0);
        // 54 kg/h / 0.75 = 72 L/h; at 100 s per lap = 2 L/lap.
        input.fuel_use_per_hour = Some(54.0);
        let (state, _) = model.update(&input, &FuelSettings::default());
        assert!((state.per_lap.unwrap() - 2.0).abs() < 1e-4);
        assert!(state.per_lap_is_estimate);
    }

    #[test]
    fn pit_and_caution_laps_are_excluded() {
        let mut model = FuelModel::default();
        let settings = FuelSettings::default();
        let mut input = base();
        input.fuel_level = Some(40.0);
        model.update(&input, &settings);
        // Lap 1 with a pit-road visit.
        input.lap_completed = 1;
        input.fuel_level = Some(38.0);
        model.update(&input, &settings);
        input.on_pit_road = true;
        input.lap_dist_pct = 0.5;
        model.update(&input, &settings);
        input.on_pit_road = false;
        input.lap_dist_pct = 0.0;
        input.lap_completed = 2;
        input.fuel_level = Some(36.0);
        let (state, recorded) = model.update(&input, &settings);
        assert!(recorded);
        assert!(!state.history.last().unwrap().clean);
        // A caution lap.
        input.caution = true;
        input.lap_completed = 3;
        input.fuel_level = Some(34.0);
        let (state, _) = model.update(&input, &settings);
        assert!(!state.history.last().unwrap().clean);
    }

    #[test]
    fn refuel_or_tow_invalidates_lap() {
        let mut model = FuelModel::default();
        let settings = FuelSettings::default();
        let mut input = base();
        input.fuel_level = Some(20.0);
        input.lap_completed = 1;
        model.update(&input, &settings);
        input.lap_completed = 2;
        input.fuel_level = Some(18.0);
        model.update(&input, &settings);
        input.lap_dist_pct = 0.2;
        input.fuel_level = Some(17.5);
        model.update(&input, &settings);
        input.lap_dist_pct = 0.6; // teleport
        model.update(&input, &settings);
        input.lap_completed = 3;
        input.lap_dist_pct = 0.0;
        input.fuel_level = Some(16.0);
        let (state, _) = model.update(&input, &settings);
        assert!(!state.history.last().unwrap().clean);
    }

    #[test]
    fn timed_race_laps_to_finish() {
        let mut model = FuelModel::default();
        let mut input = base();
        input.laps_remain = Some(32_767);
        input.time_remain = Some(950.0);
        input.lap_dist_pct = 0.25;
        input.fuel_level = Some(10.0);
        let (state, _) = model.update(&input, &FuelSettings::default());
        // ceil(950/100 + 0.25) = 10 crossings, 9.75 laps of distance.
        assert!((state.laps_to_finish.unwrap() - 9.75).abs() < 1e-4);
    }

    #[test]
    fn pit_window() {
        // 20 laps to go at 2 L/lap with a 45 L tank and 30 L on board:
        // need (20 + 1) × 2 − 30 = 12 L, can stop from now until lap +15.
        let add = fuel_to_add(20.0, 1.0, 2.0, 30.0, Some(45.0));
        assert!((add - 12.0).abs() < 1e-4);
        let add = fuel_to_add(40.0, 1.0, 2.0, 10.0, Some(45.0));
        assert!((add - 35.0).abs() < 1e-4, "capped by the tank");
    }

    proptest! {
        /// Fuel to add never exceeds the room left in the tank, and is
        /// never negative.
        #[test]
        fn fuel_to_add_within_tank(
            laps in 0f32..500.0,
            margin in -5f32..10.0,
            per_lap in 0.01f32..20.0,
            level in 0f32..200.0,
            capacity in 1f32..200.0,
        ) {
            let add = fuel_to_add(laps, margin, per_lap, level, Some(capacity));
            prop_assert!(add >= 0.0);
            prop_assert!(add <= (capacity - level).max(0.0) + 1e-3);
        }
    }
}
