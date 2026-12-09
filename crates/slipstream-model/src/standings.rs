//! Standings (W3), PRD "Data model → Standings".
//!
//! Race: official order from `CarIdxPosition` (cars not yet scored follow in
//! live order); live order by laps + lap distance. Interval and gap come from
//! `CarIdxF2Time` relative to the class leader; the lap-down badge counts
//! full laps behind the class leader.
//!
//! Qualify and practice: order by best lap; gap to the class's fastest lap.
//!
//! Pace car and spectators never appear. Disconnected drivers stay, flagged.

use std::collections::HashMap;
use std::sync::Arc;

use crate::input::{FieldFrame, MAX_CARS, TrackSurface};
use crate::snapshot::{ClassInfo, DriverCard, StandingRow, Standings};

#[derive(Debug, Clone)]
pub struct StandingsModel {
    /// Lap on which each car last left pit road (its out-lap).
    pit_exit_lap: Vec<Option<i32>>,
    was_on_pit_road: Vec<bool>,
}

impl Default for StandingsModel {
    fn default() -> Self {
        Self {
            pit_exit_lap: vec![None; MAX_CARS],
            was_on_pit_road: vec![false; MAX_CARS],
        }
    }
}

pub struct StandingsContext<'a> {
    pub player_ix: Option<usize>,
    pub is_race: bool,
    pub drivers: &'a [Option<Arc<DriverCard>>],
    /// Continuous progress (laps + fraction) per car, from the relative model.
    pub progress: &'a dyn Fn(usize) -> Option<f32>,
}

fn positive(v: f32) -> Option<f32> {
    (v.is_finite() && v > 0.0).then_some(v)
}

impl StandingsModel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn update(&mut self, field: &FieldFrame, ctx: &StandingsContext<'_>) -> Standings {
        // Out-lap tracking.
        for ix in 0..MAX_CARS {
            let on_pit = field.on_pit_road[ix];
            if self.was_on_pit_road[ix] && !on_pit {
                self.pit_exit_lap[ix] = Some(field.lap[ix]);
            }
            self.was_on_pit_road[ix] = on_pit;
        }

        let competitors: Vec<(usize, Arc<DriverCard>)> = (0..MAX_CARS)
            .filter_map(|ix| {
                let card = ctx.drivers.get(ix).cloned().flatten()?;
                card.is_competitor.then_some((ix, card))
            })
            .collect();

        let progress = |ix: usize| -> f32 {
            let in_world = field.track_surface[ix] != TrackSurface::NotInWorld;
            match (ctx.progress)(ix) {
                Some(p) if in_world => p,
                _ => field.lap_completed[ix].max(0) as f32,
            }
        };

        // Live order: progress, descending; disconnected cars last.
        let mut live: Vec<usize> = competitors.iter().map(|(ix, _)| *ix).collect();
        live.sort_by(|&a, &b| {
            let da = field.track_surface[a] == TrackSurface::NotInWorld;
            let db = field.track_surface[b] == TrackSurface::NotInWorld;
            da.cmp(&db)
                .then(progress(b).total_cmp(&progress(a)))
                .then(a.cmp(&b))
        });

        // Official order.
        let mut official: Vec<usize> = live.clone();
        if ctx.is_race {
            official.sort_by_key(|&ix| {
                let pos = field.position[ix];
                let live_rank = live.iter().position(|&l| l == ix).unwrap_or(MAX_CARS);
                if pos > 0 {
                    (0, pos as usize, ix)
                } else {
                    (1, live_rank, ix)
                }
            });
        } else {
            official.sort_by(|&a, &b| {
                let ba = positive(field.best_lap_time[a]);
                let bb = positive(field.best_lap_time[b]);
                match (ba, bb) {
                    (Some(x), Some(y)) => x.total_cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => {
                        let pa = field.position[a];
                        let pb = field.position[b];
                        (pa <= 0).cmp(&(pb <= 0)).then(pa.cmp(&pb))
                    }
                }
                .then(a.cmp(&b))
            });
        }

        let card_of: HashMap<usize, Arc<DriverCard>> = competitors.iter().cloned().collect();
        let class_of = |ix: usize| card_of.get(&ix).map_or(0, |c| c.class_id);

        // Class info in order of first appearance in the official order.
        let mut classes: Vec<ClassInfo> = Vec::new();
        for &ix in &official {
            let Some(card) = card_of.get(&ix) else {
                continue;
            };
            match classes.iter_mut().find(|c| c.id == card.class_id) {
                Some(c) => c.car_count += 1,
                None => classes.push(ClassInfo {
                    id: card.class_id,
                    name: card.class_name.clone(),
                    colour: card.class_colour,
                    car_count: 1,
                }),
            }
        }

        let live_rank: HashMap<usize, usize> =
            live.iter().enumerate().map(|(r, &ix)| (ix, r)).collect();
        let mut live_class_counter: HashMap<i32, i32> = HashMap::new();
        let mut live_class_rank: HashMap<usize, i32> = HashMap::new();
        for &ix in &live {
            let n = live_class_counter.entry(class_of(ix)).or_insert(0);
            *n += 1;
            live_class_rank.insert(ix, *n);
        }

        let mut rows = Vec::with_capacity(official.len());
        let mut class_counter: HashMap<i32, i32> = HashMap::new();
        let mut class_leader: HashMap<i32, usize> = HashMap::new();
        let mut class_prev: HashMap<i32, usize> = HashMap::new();
        for (rank, &ix) in official.iter().enumerate() {
            let Some(card) = card_of.get(&ix).cloned() else {
                continue;
            };
            let class = card.class_id;
            let class_rank = {
                let n = class_counter.entry(class).or_insert(0);
                *n += 1;
                *n
            };
            let leader = *class_leader.entry(class).or_insert(ix);
            let prev = class_prev.insert(class, ix);

            let surface = field.track_surface[ix];
            let disconnected = surface == TrackSurface::NotInWorld;
            let best = positive(field.best_lap_time[ix]);

            let (gap, interval, laps_down) = if ctx.is_race {
                let f2 = |c: usize| field.f2_time[c];
                let scored = field.position[ix] > 0 && field.position[leader] > 0;
                let gap = (scored && ix != leader).then(|| (f2(ix) - f2(leader)).max(0.0));
                let interval = match prev {
                    Some(p) if scored && field.position[p] > 0 => Some((f2(ix) - f2(p)).max(0.0)),
                    _ => None,
                };
                let laps_down = if ix == leader {
                    0
                } else {
                    (progress(leader) - progress(ix)).floor().max(0.0) as i32
                };
                (gap, interval, laps_down)
            } else {
                let leader_best = positive(field.best_lap_time[leader]);
                let gap = match (best, leader_best) {
                    (Some(b), Some(l)) if ix != leader => Some(b - l),
                    _ => None,
                };
                let interval = match (best, prev.and_then(|p| positive(field.best_lap_time[p]))) {
                    (Some(b), Some(p)) => Some(b - p),
                    _ => None,
                };
                (gap, interval, 0)
            };

            let position = if ctx.is_race && field.position[ix] > 0 {
                field.position[ix]
            } else {
                rank as i32 + 1
            };
            let class_position = if ctx.is_race && field.class_position[ix] > 0 {
                field.class_position[ix]
            } else {
                class_rank
            };

            rows.push(StandingRow {
                car_ix: ix,
                driver: card,
                position,
                class_position,
                live_position: live_rank.get(&ix).map_or(0, |r| *r as i32 + 1),
                live_class_position: live_class_rank.get(&ix).copied().unwrap_or(0),
                laps_completed: field.lap_completed[ix].max(0),
                laps_down,
                gap,
                interval,
                last_lap: positive(field.last_lap_time[ix]),
                best_lap: best,
                on_pit_road: field.on_pit_road[ix],
                in_pit_stall: surface == TrackSurface::InPitStall,
                out_lap: !field.on_pit_road[ix] && self.pit_exit_lap[ix] == Some(field.lap[ix]),
                disconnected,
                is_player: ctx.player_ix == Some(ix),
            });
        }

        let row_ix: HashMap<usize, usize> = rows
            .iter()
            .enumerate()
            .map(|(r, row)| (row.car_ix, r))
            .collect();
        let live_order = live
            .iter()
            .filter_map(|ix| row_ix.get(ix).copied())
            .collect();

        Standings {
            rows,
            live_order,
            classes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cards(n: usize) -> Vec<Option<Arc<DriverCard>>> {
        (0..n)
            .map(|ix| Some(Arc::new(DriverCard::test_card(ix))))
            .collect()
    }

    #[test]
    fn race_official_order_gaps_and_laps_down() {
        let drivers = cards(4);
        let mut field = FieldFrame::default();
        // Car 2 leads, car 0 second (+3.5 s), car 1 a lap down, car 3 disconnected.
        for (ix, pos, f2, lapc) in [
            (2, 1, 0.0, 10),
            (0, 2, 3.5, 10),
            (1, 3, 110.0, 9),
            (3, 4, 200.0, 8),
        ] {
            field.position[ix] = pos;
            field.f2_time[ix] = f2;
            field.lap_completed[ix] = lapc;
            field.lap[ix] = lapc + 1;
            field.track_surface[ix] = TrackSurface::OnTrack;
        }
        field.track_surface[3] = TrackSurface::NotInWorld;
        let progress = |ix: usize| -> Option<f32> {
            Some(match ix {
                2 => 10.5,
                0 => 10.47,
                1 => 9.4,
                _ => 8.0,
            })
        };
        let ctx = StandingsContext {
            player_ix: Some(0),
            is_race: true,
            drivers: &drivers,
            progress: &progress,
        };
        let s = StandingsModel::default().update(&field, &ctx);
        let order: Vec<_> = s.rows.iter().map(|r| r.car_ix).collect();
        assert_eq!(order, vec![2, 0, 1, 3]);
        assert_eq!(s.rows[0].gap, None);
        assert!((s.rows[1].gap.unwrap() - 3.5).abs() < 1e-4);
        assert!((s.rows[1].interval.unwrap() - 3.5).abs() < 1e-4);
        assert_eq!(s.rows[2].laps_down, 1);
        assert!(s.rows[3].disconnected);
        assert!(s.rows[1].is_player);
        assert_eq!(s.classes.len(), 1);
        assert_eq!(s.classes[0].car_count, 4);
        // Disconnected car is last in live order too.
        assert_eq!(s.rows[*s.live_order.last().unwrap()].car_ix, 3);
    }

    #[test]
    fn qualify_orders_by_best_lap() {
        let drivers = cards(3);
        let mut field = FieldFrame::default();
        field.best_lap_time[0] = 101.0;
        field.best_lap_time[1] = 100.0;
        field.best_lap_time[2] = -1.0;
        for surface in field.track_surface.iter_mut().take(3) {
            *surface = TrackSurface::OnTrack;
        }
        let progress = |_: usize| -> Option<f32> { None };
        let ctx = StandingsContext {
            player_ix: Some(0),
            is_race: false,
            drivers: &drivers,
            progress: &progress,
        };
        let s = StandingsModel::default().update(&field, &ctx);
        let order: Vec<_> = s.rows.iter().map(|r| r.car_ix).collect();
        assert_eq!(order, vec![1, 0, 2]);
        assert!((s.rows[1].gap.unwrap() - 1.0).abs() < 1e-4);
        assert_eq!(s.rows[1].position, 2);
        assert_eq!(s.rows[2].gap, None);
    }

    #[test]
    fn pace_car_never_appears() {
        let mut drivers = cards(2);
        let mut pace = DriverCard::test_card(1);
        pace.is_competitor = false;
        drivers[1] = Some(Arc::new(pace));
        let field = FieldFrame::default();
        let progress = |_: usize| -> Option<f32> { None };
        let ctx = StandingsContext {
            player_ix: None,
            is_race: true,
            drivers: &drivers,
            progress: &progress,
        };
        let s = StandingsModel::default().update(&field, &ctx);
        assert_eq!(s.rows.len(), 1);
    }
}
