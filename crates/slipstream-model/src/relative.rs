//! Relative (W4): cars around the player on track, with time gaps.
//!
//! Algorithm (PRD "Data model → Relative gap"):
//! - `gap = CarIdxEstTime[car] − CarIdxEstTime[player]`, wrapped into the
//!   half-lap window `(−L/2, +L/2]` where `L` is the player's estimated lap
//!   time. Positive means the car is ahead on track.
//! - Ordering uses the wrapped lap-distance delta. A car exactly half a lap
//!   away would flip between ahead and behind every frame, so a car keeps
//!   its side until the delta passes the half-lap boundary by more than
//!   [`SIDE_HYSTERESIS`] (0.5% of a lap).
//! - `CarIdxLap` and `CarIdxLapDistPct` are not updated atomically at the
//!   start/finish line; [`ProgressTracker`] repairs the one-frame mismatch so
//!   the lapping colour does not flicker.
//! - Displayed gaps use an EMA with a 200 ms time constant; ordering and
//!   colours use raw values.

use std::sync::Arc;

use crate::input::{FieldFrame, MAX_CARS, TrackSurface};
use crate::snapshot::DriverCard;

/// 0.5% of a lap.
pub const SIDE_HYSTERESIS: f32 = 0.005;
/// Time constant of the displayed-gap EMA.
pub const GAP_SMOOTHING_TAU_S: f32 = 0.2;

/// Wraps a lap-fraction delta into `(−0.5, 0.5]`.
pub fn wrap_lap_fraction(delta: f32) -> f32 {
    let mut d = delta.rem_euclid(1.0);
    if d > 0.5 {
        d -= 1.0;
    }
    d
}

/// Wraps a time gap into `(−L/2, L/2]`.
pub fn wrap_gap(gap: f32, lap_time: f32) -> f32 {
    if lap_time.is_nan() || lap_time <= 0.0 || !gap.is_finite() {
        return gap;
    }
    let mut g = gap.rem_euclid(lap_time);
    if g > lap_time / 2.0 {
        g -= lap_time;
    }
    g
}

/// Continuous race progress (`laps + lap fraction`) for one car, repaired at
/// the start/finish line.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProgressTracker {
    last: Option<f32>,
}

impl ProgressTracker {
    /// Feeds `CarIdxLap` and `CarIdxLapDistPct`; returns continuous progress.
    pub fn update(&mut self, lap: i32, pct: f32) -> f32 {
        let pct = pct.clamp(0.0, 1.0);
        let mut progress = lap as f32 + pct;
        if let Some(last) = self.last {
            let jump = progress - last;
            // Lap counter already incremented, distance not yet wrapped.
            if jump > 0.5 && pct > 1.0 - SIDE_HYSTERESIS * 2.0 {
                progress -= 1.0;
            // Distance wrapped, lap counter not yet incremented.
            } else if jump < -0.5 && pct < SIDE_HYSTERESIS * 2.0 {
                progress += 1.0;
            }
        }
        self.last = Some(progress);
        progress
    }

    pub fn reset(&mut self) {
        self.last = None;
    }
}

/// Lap relationship of a car to the player, for the relative colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum LapStatus {
    /// Same lap: white.
    #[default]
    SameLap,
    /// The car is at least a lap ahead in the race and is lapping you: red.
    Lapping,
    /// The car is at least a lap behind: blue.
    Lapped,
}

/// One row of the relative.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RelativeRow {
    pub car_ix: usize,
    #[serde(skip)]
    pub driver: Option<Arc<DriverCard>>,
    pub position: i32,
    pub class_position: i32,
    /// Smoothed gap in seconds; positive = ahead on track.
    pub gap: f32,
    /// Wrapped lap-distance delta; positive = ahead on track.
    pub distance: f32,
    pub lap_status: LapStatus,
    pub on_pit_road: bool,
    pub is_player: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct CarState {
    progress: ProgressTracker,
    /// Side the car was on last frame: +1 ahead, −1 behind.
    side: Option<i8>,
    smoothed_gap: Option<f32>,
}

/// Retained per-car state for the relative.
#[derive(Debug, Clone)]
pub struct RelativeModel {
    cars: Vec<CarState>,
    last_time: Option<f64>,
}

impl Default for RelativeModel {
    fn default() -> Self {
        Self {
            cars: vec![CarState::default(); MAX_CARS],
            last_time: None,
        }
    }
}

/// Inputs that come from the session YAML rather than the frame.
pub struct RelativeContext<'a> {
    pub player_ix: usize,
    pub est_lap_time: f32,
    pub is_race: bool,
    pub drivers: &'a [Option<Arc<DriverCard>>],
}

impl RelativeModel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Continuous progress of every car (computed during [`Self::update`]).
    pub fn progress(&self, car_ix: usize) -> Option<f32> {
        self.cars.get(car_ix).and_then(|c| c.progress.last)
    }

    /// Computes the relative, sorted from furthest ahead to furthest behind,
    /// including the player row.
    pub fn update(
        &mut self,
        session_time: f64,
        field: &FieldFrame,
        ctx: &RelativeContext<'_>,
    ) -> Vec<RelativeRow> {
        let dt = match self.last_time {
            Some(t) if session_time > t => (session_time - t) as f32,
            _ => 0.0,
        };
        self.last_time = Some(session_time);
        let alpha = if dt > 0.0 {
            1.0 - (-dt / GAP_SMOOTHING_TAU_S).exp()
        } else {
            1.0
        };

        let player = ctx.player_ix;
        let in_world = |ix: usize| {
            field.track_surface.get(ix).copied().unwrap_or_default() != TrackSurface::NotInWorld
                && field.lap_dist_pct.get(ix).copied().unwrap_or(-1.0) >= 0.0
        };

        // Progress of every car in the world, so S/F repairs see every frame.
        for ix in 0..MAX_CARS {
            if in_world(ix) {
                let lap = field.lap.get(ix).copied().unwrap_or(0);
                let pct = field.lap_dist_pct.get(ix).copied().unwrap_or(0.0);
                if let Some(car) = self.cars.get_mut(ix) {
                    car.progress.update(lap, pct);
                }
            } else if let Some(car) = self.cars.get_mut(ix) {
                *car = CarState::default();
            }
        }

        if player >= MAX_CARS || !in_world(player) {
            return Vec::new();
        }
        let player_pct = field.lap_dist_pct[player];
        let player_est = field.est_time[player];
        let player_progress = self.cars[player].progress.last.unwrap_or(0.0);
        let lap_time = if ctx.est_lap_time > 0.0 {
            ctx.est_lap_time
        } else {
            100.0
        };

        let mut rows = Vec::with_capacity(MAX_CARS);
        for ix in 0..MAX_CARS {
            let Some(driver) = ctx.drivers.get(ix).cloned().flatten() else {
                continue;
            };
            if !driver.is_competitor || !in_world(ix) {
                continue;
            }
            let is_player = ix == player;
            let state = &mut self.cars[ix];

            let (distance, gap, lap_status) = if is_player {
                (0.0, 0.0, LapStatus::SameLap)
            } else {
                let raw = wrap_lap_fraction(field.lap_dist_pct[ix] - player_pct);
                let distance = apply_side_hysteresis(raw, state.side);
                state.side = Some(if distance >= 0.0 { 1 } else { -1 });

                // Time gap, forced onto the same side as the ordering.
                let mut gap = wrap_gap(field.est_time[ix] - player_est, lap_time);
                if distance >= 0.0 && gap < 0.0 && distance > 0.25 {
                    gap += lap_time;
                } else if distance < 0.0 && gap > 0.0 && distance < -0.25 {
                    gap -= lap_time;
                }

                let progress = state.progress.last.unwrap_or(0.0);
                let lap_diff = (progress - player_progress - distance).round() as i32;
                let lap_status = if !ctx.is_race {
                    LapStatus::SameLap
                } else if lap_diff >= 1 {
                    LapStatus::Lapping
                } else if lap_diff <= -1 {
                    LapStatus::Lapped
                } else {
                    LapStatus::SameLap
                };
                (distance, gap, lap_status)
            };

            let smoothed = match state.smoothed_gap {
                Some(prev) if (gap - prev).abs() < 2.0 => prev + alpha * (gap - prev),
                _ => gap,
            };
            state.smoothed_gap = Some(smoothed);

            rows.push(RelativeRow {
                car_ix: ix,
                driver: Some(driver),
                position: field.position.get(ix).copied().unwrap_or(0),
                class_position: field.class_position.get(ix).copied().unwrap_or(0),
                gap: smoothed,
                distance,
                lap_status,
                on_pit_road: field.on_pit_road.get(ix).copied().unwrap_or(false),
                is_player,
            });
        }

        rows.sort_by(|a, b| {
            b.distance
                .total_cmp(&a.distance)
                .then(a.car_ix.cmp(&b.car_ix))
        });
        rows
    }
}

/// Keeps a car on its previous side while it is within the hysteresis band
/// around the half-lap boundary.
fn apply_side_hysteresis(raw: f32, previous_side: Option<i8>) -> f32 {
    let near_boundary = raw.abs() > 0.5 - SIDE_HYSTERESIS;
    match previous_side {
        Some(1) if raw < 0.0 && near_boundary => raw + 1.0,
        Some(-1) if raw > 0.0 && near_boundary => raw - 1.0,
        _ => raw,
    }
}

/// Splits a sorted relative into the player row plus up to `ahead` cars
/// ahead and `behind` cars behind (widget setting, default 3/3).
pub fn window(rows: &[RelativeRow], ahead: usize, behind: usize) -> &[RelativeRow] {
    let Some(player) = rows.iter().position(|r| r.is_player) else {
        return &[];
    };
    let start = player.saturating_sub(ahead);
    let end = (player + 1 + behind).min(rows.len());
    &rows[start..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn card(ix: usize) -> Option<Arc<DriverCard>> {
        Some(Arc::new(DriverCard::test_card(ix)))
    }

    fn field_with(cars: &[(usize, i32, f32, f32)]) -> FieldFrame {
        let mut field = FieldFrame::default();
        for &(ix, lap, pct, est) in cars {
            field.lap[ix] = lap;
            field.lap_dist_pct[ix] = pct;
            field.est_time[ix] = est;
            field.track_surface[ix] = TrackSurface::OnTrack;
            field.position[ix] = ix as i32 + 1;
        }
        field
    }

    fn ctx(drivers: &[Option<Arc<DriverCard>>]) -> RelativeContext<'_> {
        RelativeContext {
            player_ix: 0,
            est_lap_time: 100.0,
            is_race: true,
            drivers,
        }
    }

    #[test]
    fn wraps() {
        assert!((wrap_lap_fraction(0.9) + 0.1).abs() < 1e-6);
        assert!((wrap_lap_fraction(-0.9) - 0.1).abs() < 1e-6);
        assert!((wrap_lap_fraction(0.5) - 0.5).abs() < 1e-6);
        assert!((wrap_gap(95.0, 100.0) + 5.0).abs() < 1e-4);
        assert!((wrap_gap(-95.0, 100.0) - 5.0).abs() < 1e-4);
        assert!((wrap_gap(50.0, 100.0) - 50.0).abs() < 1e-4);
    }

    #[test]
    fn orders_and_gaps_across_start_finish() {
        let drivers: Vec<_> = (0..4).map(card).collect();
        let mut model = RelativeModel::default();
        // Player at 0.99, car 1 just crossed S/F at 0.01 (ahead by 2%),
        // car 2 behind at 0.95, car 3 a lap down right behind.
        let field = field_with(&[
            (0, 5, 0.99, 99.0),
            (1, 6, 0.01, 1.0),
            (2, 5, 0.95, 95.0),
            (3, 4, 0.97, 97.0),
        ]);
        let rows = model.update(1.0, &field, &ctx(&drivers));
        let order: Vec<_> = rows.iter().map(|r| r.car_ix).collect();
        assert_eq!(order, vec![1, 0, 3, 2]);
        let ahead = &rows[0];
        assert!((ahead.gap - 2.0).abs() < 1e-3, "gap {}", ahead.gap);
        assert_eq!(ahead.lap_status, LapStatus::SameLap);
        assert_eq!(rows[2].lap_status, LapStatus::Lapped);
        assert!((rows[3].gap + 4.0).abs() < 1e-3);
    }

    #[test]
    fn lapping_car_is_red() {
        let drivers: Vec<_> = (0..2).map(card).collect();
        let mut model = RelativeModel::default();
        let field = field_with(&[(0, 5, 0.50, 50.0), (1, 6, 0.48, 48.0)]);
        let rows = model.update(1.0, &field, &ctx(&drivers));
        let other = rows.iter().find(|r| r.car_ix == 1).unwrap();
        assert_eq!(other.lap_status, LapStatus::Lapping);
        assert!(other.gap < 0.0);
    }

    #[test]
    fn non_race_has_no_lap_colours() {
        let drivers: Vec<_> = (0..2).map(card).collect();
        let mut model = RelativeModel::default();
        let field = field_with(&[(0, 5, 0.50, 50.0), (1, 9, 0.48, 48.0)]);
        let mut c = ctx(&drivers);
        c.is_race = false;
        let rows = model.update(1.0, &field, &c);
        assert!(rows.iter().all(|r| r.lap_status == LapStatus::SameLap));
    }

    #[test]
    fn gap_is_smoothed_with_200ms_ema() {
        let drivers: Vec<_> = (0..2).map(card).collect();
        let mut model = RelativeModel::default();
        model.update(
            0.0,
            &field_with(&[(0, 1, 0.5, 50.0), (1, 1, 0.52, 51.0)]),
            &ctx(&drivers),
        );
        // Gap steps from 1.0 to 1.5; after one 1/60 s frame the display moves
        // by alpha = 1 - exp(-(1/60)/0.2) ≈ 0.08 of the step.
        let rows = model.update(
            1.0 / 60.0,
            &field_with(&[(0, 1, 0.5, 50.0), (1, 1, 0.52, 51.5)]),
            &ctx(&drivers),
        );
        let gap = rows.iter().find(|r| r.car_ix == 1).unwrap().gap;
        assert!(gap > 1.03 && gap < 1.05, "gap {gap}");
    }

    #[test]
    fn half_lap_boundary_has_hysteresis() {
        assert!((apply_side_hysteresis(-0.499, Some(1)) - 0.501).abs() < 1e-6);
        assert!((apply_side_hysteresis(-0.40, Some(1)) + 0.40).abs() < 1e-6);
        assert!((apply_side_hysteresis(0.499, Some(-1)) + 0.501).abs() < 1e-6);
    }

    #[test]
    fn window_picks_cars_around_player() {
        let drivers: Vec<_> = (0..8).map(card).collect();
        let mut model = RelativeModel::default();
        let cars: Vec<_> = (0..8)
            .map(|ix| (ix, 1, 0.1 + ix as f32 * 0.05, 10.0 + ix as f32 * 5.0))
            .collect();
        let rows = model.update(1.0, &field_with(&cars), &ctx(&drivers));
        let w = window(&rows, 3, 3);
        assert_eq!(w.len(), 4); // player is last on track: 3 ahead, 0 behind
        assert!(w.last().unwrap().is_player);
    }

    #[test]
    fn progress_repairs_non_atomic_sf_crossing() {
        let mut t = ProgressTracker::default();
        assert!((t.update(3, 0.995) - 3.995).abs() < 1e-5);
        // Lap counter increments one frame before the distance wraps.
        assert!((t.update(4, 0.998) - 3.998).abs() < 1e-5);
        assert!((t.update(4, 0.002) - 4.002).abs() < 1e-5);
        // Distance wraps one frame before the lap counter increments.
        let mut t = ProgressTracker::default();
        t.update(3, 0.997);
        assert!((t.update(3, 0.001) - 4.001).abs() < 1e-5);
        assert!((t.update(4, 0.004) - 4.004).abs() < 1e-5);
    }

    proptest! {
        /// The relative order never flickers at the start/finish line: as a
        /// pack of cars crosses S/F together, with the lap counter and the
        /// distance updated in either order, every car's ahead/behind side
        /// and lap status relative to the player stays constant.
        #[test]
        fn ordering_never_flickers_at_sf(
            // Offsets keep every car out of the S/F band on the first frame: a car
            // first seen mid-way through a non-atomic update is ambiguous.
            offsets in proptest::collection::vec(-0.025f32..0.025, 1..8),
            lap_first in proptest::collection::vec(any::<bool>(), 8),
            step in 0.0005f32..0.002,
        ) {
            let n = offsets.len() + 1;
            let drivers: Vec<_> = (0..n).map(card).collect();
            let mut model = RelativeModel::default();
            let mut first: Option<Vec<(usize, bool, LapStatus)>> = None;
            let mut base = 0.97f32;
            let mut frame = 0;
            while base < 1.03 {
                let mut cars = Vec::new();
                for ix in 0..n {
                    let off = if ix == 0 { 0.0 } else { offsets[ix - 1] };
                    let abs = base + off;
                    let crossed = abs >= 1.0;
                    let pct = abs.rem_euclid(1.0);
                    // Near S/F, emulate the non-atomic update order.
                    let mut lap = 10 + i32::from(crossed);
                    let near = (abs - 1.0).abs() < 0.002;
                    if near && lap_first[ix % 8] && !crossed { lap += 1; }
                    if near && !lap_first[ix % 8] && crossed { lap -= 1; }
                    cars.push((ix, lap, pct, pct * 100.0));
                }
                let rows = model.update(frame as f64 / 60.0, &field_with(&cars), &ctx(&drivers));
                let sides: Vec<_> = {
                    let mut s: Vec<_> = rows.iter().filter(|r| !r.is_player)
                        .map(|r| (r.car_ix, r.distance >= 0.0, r.lap_status)).collect();
                    s.sort_by_key(|x| x.0);
                    s
                };
                match &first {
                    None => first = Some(sides),
                    Some(f) => prop_assert_eq!(f, &sides),
                }
                base += step;
                frame += 1;
            }
        }
    }
}
