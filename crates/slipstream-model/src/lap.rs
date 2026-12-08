//! Lap model (W1): live deltas, predicted lap and stint.
//!
//! Predicted lap = reference lap + live delta. A delta freezes at its last
//! valid value while the SDK's `_OK` flag is false; it never blanks. The
//! stint resets when the car leaves its pit stall.

use crate::input::{PlayerFrame, TrackSurface};
use crate::snapshot::{DeltaInfo, LapState};

#[derive(Debug, Clone, Copy, Default)]
struct Frozen {
    value: Option<f32>,
}

impl Frozen {
    fn update(&mut self, value: Option<f32>, ok: bool) -> (Option<f32>, bool) {
        let live = ok && value.is_some_and(f32::is_finite);
        if live {
            self.value = value;
        }
        (self.value, live)
    }
}

#[derive(Debug, Clone, Default)]
pub struct LapModel {
    best: Frozen,
    session_best: Frozen,
    last: Frozen,
    optimal: Frozen,
    stint_start: Option<(f64, i32)>,
    was_in_stall: bool,
}

/// Inputs from outside the player frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct LapContext {
    pub player_surface: TrackSurface,
    pub session_best: Option<f32>,
    pub session_best_is_player: bool,
    pub position: i32,
    pub class_position: i32,
}

fn positive(v: Option<f32>) -> Option<f32> {
    v.filter(|t| t.is_finite() && *t > 0.0)
}

fn info(delta: (Option<f32>, bool), reference: Option<f32>) -> DeltaInfo {
    DeltaInfo {
        delta: delta.0,
        is_live: delta.1,
        reference_time: reference,
        predicted: match (reference, delta.0) {
            (Some(r), Some(d)) => Some(r + d),
            _ => None,
        },
    }
}

impl LapModel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn update(&mut self, p: &PlayerFrame, ctx: &LapContext) -> LapState {
        let in_stall = ctx.player_surface == TrackSurface::InPitStall;
        if self.stint_start.is_none() || (self.was_in_stall && !in_stall) {
            self.stint_start = Some((p.session_time, p.lap_completed));
        }
        self.was_in_stall = in_stall;
        let (stint_t0, stint_lap0) = self
            .stint_start
            .unwrap_or((p.session_time, p.lap_completed));

        let best = positive(p.lap_best_lap_time);
        let last = positive(p.lap_last_lap_time);
        let session_best = positive(ctx.session_best);

        LapState {
            lap: p.lap,
            laps_completed: p.lap_completed.max(0),
            current: p.lap_current_lap_time.max(0.0),
            last,
            best,
            best_is_session_best: ctx.session_best_is_player
                || matches!((best, session_best), (Some(b), Some(s)) if b <= s + 1e-4),
            session_best,
            personal_best: info(
                self.best
                    .update(p.lap_delta_to_best, p.lap_delta_to_best_ok),
                best,
            ),
            session_best_delta: info(
                self.session_best
                    .update(p.lap_delta_to_session_best, p.lap_delta_to_session_best_ok),
                session_best,
            ),
            last_lap_delta: info(
                self.last
                    .update(p.lap_delta_to_last, p.lap_delta_to_last_ok),
                last,
            ),
            // The SDK publishes no optimal lap time, so there is no predicted
            // lap for this reference; the delta alone is shown.
            optimal_delta: info(
                self.optimal
                    .update(p.lap_delta_to_optimal, p.lap_delta_to_optimal_ok),
                None,
            ),
            stint_laps: (p.lap_completed - stint_lap0).max(0),
            stint_time: (p.session_time - stint_t0).max(0.0) as f32,
            tyre_sets: p.tire_sets_used,
            position: ctx.position,
            class_position: ctx.class_position,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> PlayerFrame {
        PlayerFrame {
            lap_best_lap_time: Some(107.522),
            lap_delta_to_best: Some(0.166),
            lap_delta_to_best_ok: true,
            ..PlayerFrame::default()
        }
    }

    #[test]
    fn predicted_is_best_plus_delta() {
        let mut model = LapModel::default();
        let state = model.update(&frame(), &LapContext::default());
        let predicted = state.personal_best.predicted.unwrap();
        assert!((predicted - 107.688).abs() < 1e-3);
        assert!(state.personal_best.is_live);
    }

    #[test]
    fn delta_freezes_when_not_ok() {
        let mut model = LapModel::default();
        model.update(&frame(), &LapContext::default());
        let mut f = frame();
        f.lap_delta_to_best = Some(9.9);
        f.lap_delta_to_best_ok = false;
        let state = model.update(&f, &LapContext::default());
        assert_eq!(state.personal_best.delta, Some(0.166));
        assert!(!state.personal_best.is_live);
    }

    #[test]
    fn stint_resets_when_leaving_the_stall() {
        let mut model = LapModel::default();
        let mut f = frame();
        f.session_time = 100.0;
        f.lap_completed = 3;
        let mut ctx = LapContext {
            player_surface: TrackSurface::InPitStall,
            ..LapContext::default()
        };
        model.update(&f, &ctx);
        f.session_time = 130.0;
        ctx.player_surface = TrackSurface::ApproachingPits;
        let state = model.update(&f, &ctx);
        assert_eq!(state.stint_time, 0.0);
        f.session_time = 250.0;
        f.lap_completed = 4;
        ctx.player_surface = TrackSurface::OnTrack;
        let state = model.update(&f, &ctx);
        assert!((state.stint_time - 120.0).abs() < 1e-3);
        assert_eq!(state.stint_laps, 1);
    }

    #[test]
    fn purple_when_best_is_session_best() {
        let mut model = LapModel::default();
        let ctx = LapContext {
            session_best: Some(107.522),
            ..LapContext::default()
        };
        assert!(model.update(&frame(), &ctx).best_is_session_best);
        let ctx = LapContext {
            session_best: Some(106.0),
            ..LapContext::default()
        };
        assert!(!model.update(&frame(), &ctx).best_is_session_best);
    }
}
