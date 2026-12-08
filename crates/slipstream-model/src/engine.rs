//! The derivation engine: one [`TelemetryFrame`] in, one [`RaceSnapshot`]
//! out. Runs on the telemetry thread right after each frame (PRD
//! "Threading rules"); budget ≤ 0.5 ms per frame for 64 cars (NFR-06).
//!
//! Discontinuities (PRD): a change of `SessionNum` or `SessionUniqueID`
//! resets the lap, fuel and stint models; a replay seek ([`Self::reset_history`])
//! resets all history; a tow or reset marks the current lap invalid.

use std::collections::{HashMap, VecDeque};
use std::f32::consts::PI;
use std::sync::Arc;

use crate::flags;
use crate::fuel::{FuelInput, FuelModel, FuelSettings};
use crate::input::{MAX_CARS, TelemetryFrame, TrackSurface};
use crate::lap::{LapContext, LapModel};
use crate::relative::{RelativeContext, RelativeModel, wrap_lap_fraction};
use crate::session::{SessionInfo, SessionType};
use crate::snapshot::{
    CarState, Connection, DriverCard, FastestLap, FlagState, INPUT_HISTORY_S, InputHistory,
    InputSample, MapCar, PitState, RaceSnapshot, RadarState, SessionSummary, ShiftPoints,
    ShiftState, SimState, TrackMapState, WeatherState, Wetness,
};
use crate::standings::{StandingsContext, StandingsModel};
use crate::track_map::{RecorderInput, TrackPath, TrackRecorder};

/// `EngineWarnings` pit speed limiter bit.
pub const ENGINE_WARNING_PIT_LIMITER: u32 = 0x10;
/// Radar distance-fill range.
const RADAR_RANGE_M: f32 = 15.0;
/// iRacing publishes this remaining time for sessions without a time limit.
const UNLIMITED_TIME_S: f64 = 604_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct EngineSettings {
    pub fuel: FuelSettings,
}

#[derive(Debug)]
pub struct DerivationEngine {
    settings: EngineSettings,
    seq: u64,
    session: Option<Arc<SessionInfo>>,
    session_yaml: Option<Arc<str>>,
    drivers: Vec<Option<Arc<DriverCard>>>,
    roster_revision: u64,
    relative: RelativeModel,
    standings: StandingsModel,
    fuel: FuelModel,
    lap: LapModel,
    recorder: Option<TrackRecorder>,
    track_paths: HashMap<i32, Arc<TrackPath>>,
    recorded_path: Option<TrackPath>,
    inputs: VecDeque<InputSample>,
    session_key: Option<(i32, i32)>,
    last_session_time: Option<f64>,
    /// Session time when each radar side last had a car (for sticky time).
    radar_seen: (Option<f64>, Option<f64>),
    last_lap_completed: Option<i32>,
    lap_crossings: u64,
}

impl Default for DerivationEngine {
    fn default() -> Self {
        Self::new(EngineSettings::default())
    }
}

impl DerivationEngine {
    pub fn new(settings: EngineSettings) -> Self {
        Self {
            settings,
            seq: 0,
            session: None,
            session_yaml: None,
            drivers: vec![None; MAX_CARS],
            roster_revision: 0,
            relative: RelativeModel::default(),
            standings: StandingsModel::default(),
            fuel: FuelModel::default(),
            lap: LapModel::default(),
            recorder: None,
            track_paths: HashMap::new(),
            recorded_path: None,
            inputs: VecDeque::with_capacity(1024),
            session_key: None,
            last_session_time: None,
            radar_seen: (None, None),
            last_lap_completed: None,
            lap_crossings: 0,
        }
    }

    pub fn set_settings(&mut self, settings: EngineSettings) {
        self.settings = settings;
    }

    /// Applies a new session YAML revision.
    pub fn set_session(&mut self, info: Arc<SessionInfo>, raw: Option<Arc<str>>) {
        let mut drivers = vec![None; MAX_CARS];
        for entry in &info.driver_info.drivers {
            if let Some(ix) = entry.car_ix() {
                drivers[ix] = Some(Arc::new(DriverCard::from_entry(entry, ix)));
            }
        }
        if drivers != self.drivers {
            self.drivers = drivers;
            self.roster_revision += 1;
        }
        let track_id = info.weekend_info.track_id;
        if self.recorder.as_ref().map(TrackRecorder::track_id) != Some(track_id) {
            self.recorder = Some(TrackRecorder::new(track_id));
        }
        self.session = Some(info);
        self.session_yaml = raw;
    }

    /// Adds a cached track path (loaded by the app from disk).
    pub fn add_track_path(&mut self, path: TrackPath) {
        self.track_paths.insert(path.track_id, Arc::new(path));
    }

    /// A path recorded since the last call, for the app to persist.
    pub fn take_recorded_path(&mut self) -> Option<TrackPath> {
        self.recorded_path.take()
    }

    /// Drops all history: replay seek or source change.
    pub fn reset_history(&mut self) {
        self.relative.reset();
        self.standings.reset();
        self.fuel.reset();
        self.lap.reset();
        self.inputs.clear();
        self.last_session_time = None;
        self.last_lap_completed = None;
        self.radar_seen = (None, None);
        if let Some(rec) = &self.recorder {
            self.recorder = Some(TrackRecorder::new(rec.track_id()));
        }
    }

    /// Derives the snapshot for one frame.
    pub fn process(&mut self, frame: &TelemetryFrame, connection: Connection) -> RaceSnapshot {
        let p = &frame.player;
        let field = &frame.field;
        self.seq += 1;

        // Discontinuities.
        let key = (p.session_num, p.session_unique_id);
        if self.session_key.is_some_and(|k| k != key) {
            self.reset_history();
        }
        self.session_key = Some(key);
        if self
            .last_session_time
            .is_some_and(|t| p.session_time + 1.0 < t)
        {
            self.reset_history();
        }
        self.last_session_time = Some(p.session_time);
        if let Some(last) = self.last_lap_completed
            && p.lap_completed > last
        {
            self.lap_crossings += 1;
        }
        self.last_lap_completed = Some(p.lap_completed);

        let info = self.session.clone().unwrap_or_default();
        let player_ix = info.player_car_ix();
        let session_entry = info.session(p.session_num);
        let session_type = session_entry.map_or(SessionType::Unknown, |s| s.kind());
        let is_race = session_type.is_race();
        let track_len_m = info.weekend_info.track_length_m();
        let est_lap_time = {
            let est = info.driver_info.driver_car_est_lap_time;
            if est > 0.0 {
                est
            } else {
                player_ix
                    .and_then(|ix| self.drivers[ix].as_ref())
                    .and_then(|d| info.driver(d.car_ix))
                    .map_or(0.0, |d| d.car_class_est_lap_time)
            }
        };
        let player_surface =
            player_ix.map_or(TrackSurface::NotInWorld, |ix| field.track_surface[ix]);

        // Relative and progress.
        let relative = match player_ix {
            Some(ix) => self.relative.update(
                p.session_time,
                field,
                &RelativeContext {
                    player_ix: ix,
                    est_lap_time,
                    is_race,
                    drivers: &self.drivers,
                },
            ),
            None => Vec::new(),
        };

        // Standings.
        let relative_model = &self.relative;
        let progress = |ix: usize| relative_model.progress(ix);
        let standings = self.standings.update(
            field,
            &StandingsContext {
                player_ix,
                is_race,
                drivers: &self.drivers,
                progress: &progress,
            },
        );

        // Session best.
        let fastest = (0..MAX_CARS)
            .filter(|ix| self.drivers[*ix].as_ref().is_some_and(|d| d.is_competitor))
            .filter_map(|ix| {
                let t = field.best_lap_time[ix];
                (t.is_finite() && t > 0.0).then_some((ix, t))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .or_else(|| {
                session_entry
                    .and_then(|s| s.results_fastest_lap.first())
                    .and_then(|f| Some((usize::try_from(f.car_idx).ok()?, f.fastest_time)))
                    .filter(|(ix, t)| *ix < MAX_CARS && *t > 0.0)
            });
        let fastest_lap = fastest.map(|(ix, time)| FastestLap {
            car_ix: ix,
            driver: self.drivers.get(ix).cloned().flatten(),
            time,
        });

        let (position, class_position) = player_ix
            .map(|ix| (field.position[ix], field.class_position[ix]))
            .unwrap_or_default();
        let player_row = standings.rows.iter().find(|r| r.is_player);
        let lap = self.lap.update(
            p,
            &LapContext {
                player_surface,
                session_best: fastest.map(|f| f.1),
                session_best_is_player: fastest.is_some_and(|f| Some(f.0) == player_ix),
                position: if position > 0 {
                    position
                } else {
                    player_row.map_or(0, |r| r.position)
                },
                class_position: if class_position > 0 {
                    class_position
                } else {
                    player_row.map_or(0, |r| r.class_position)
                },
            },
        );

        // Fuel.
        let (fuel, _) = self.fuel.update(
            &FuelInput {
                session_time: p.session_time,
                lap_completed: p.lap_completed,
                lap_dist_pct: p.lap_dist_pct,
                fuel_level: p.fuel_level,
                fuel_level_pct: p.fuel_level_pct,
                fuel_use_per_hour: p.fuel_use_per_hour,
                on_pit_road: p.on_pit_road,
                off_track: player_surface == TrackSurface::OffTrack,
                caution: flags::is_caution(p.session_flags),
                last_lap_time: p.lap_last_lap_time,
                laps_remain: p.session_laps_remain,
                time_remain: p.session_time_remain,
                est_lap_time,
                tank_capacity: info.driver_info.tank_capacity(),
                kg_per_litre: info.driver_info.fuel_kg_per_ltr(),
            },
            &self.settings.fuel,
        );

        // Radar: a safety signal, never smoothed.
        let (left, right) = match p.car_left_right {
            2 => (1, 0),
            3 => (0, 1),
            4 => (1, 1),
            5 => (2, 0),
            6 => (0, 2),
            _ => (0, 0),
        };
        let suppressed = p.on_pit_road;
        let nearest_m = if (left + right) > 0 && !suppressed && track_len_m > 0.0 {
            player_ix.and_then(|me| {
                (0..MAX_CARS)
                    .filter(|&ix| {
                        ix != me
                            && field.track_surface[ix] == TrackSurface::OnTrack
                            && !field.on_pit_road[ix]
                    })
                    .map(|ix| {
                        wrap_lap_fraction(field.lap_dist_pct[ix] - field.lap_dist_pct[me])
                            * track_len_m
                    })
                    .filter(|d| d.abs() <= RADAR_RANGE_M)
                    .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            })
        } else {
            None
        };
        // The pit lane clears the memory: bars never show there, and must not
        // reappear from before it on the way out.
        if suppressed {
            self.radar_seen = (None, None);
        } else {
            if left > 0 {
                self.radar_seen.0 = Some(p.session_time);
            }
            if right > 0 {
                self.radar_seen.1 = Some(p.session_time);
            }
        }
        let radar = RadarState {
            left: if suppressed { 0 } else { left },
            right: if suppressed { 0 } else { right },
            suppressed,
            nearest_m,
            left_seen: self.radar_seen.0,
            right_seen: self.radar_seen.1,
        };

        // Flags: a safety signal, never smoothed.
        let flag_state = FlagState {
            primary: flags::primary_flag(p.session_flags),
            active: flags::active_flags(p.session_flags),
            raw: p.session_flags,
        };

        // Pit lane helper.
        let limit = info.weekend_info.track_pit_speed_limit;
        let speed_kph = p.speed * 3.6;
        let pit_pct = info.driver_info.driver_pit_trk_pct;
        let pit = PitState {
            speed_limit_kph: (limit > 0.0).then_some(limit),
            speed_kph,
            limiter_on: p.engine_warnings & ENGINE_WARNING_PIT_LIMITER != 0,
            on_pit_road: p.on_pit_road,
            over_limit: p.on_pit_road && limit > 0.0 && speed_kph > limit + 0.5,
            distance_to_box_m: (pit_pct > 0.0 && track_len_m > 0.0)
                .then(|| wrap_lap_fraction(pit_pct - p.lap_dist_pct) * track_len_m),
            cars_in_pit_lane_ahead: player_ix.map_or(0, |me| {
                (0..MAX_CARS)
                    .filter(|&ix| ix != me && field.on_pit_road[ix])
                    .filter(|&ix| {
                        let d = wrap_lap_fraction(field.lap_dist_pct[ix] - field.lap_dist_pct[me]);
                        d > 0.0 && d < 0.25
                    })
                    .count() as u32
            }),
            service_status: p.pit_sv_status,
        };

        // Weather.
        let wind_relative = match (p.wind_dir, p.yaw_north) {
            (Some(w), Some(y)) => Some(normalise_angle(w - y)),
            _ => None,
        };
        let weather = WeatherState {
            air_temp: p.air_temp,
            track_temp: p.track_temp,
            humidity: p.relative_humidity,
            precipitation: p.precipitation,
            wetness: p.track_wetness.map_or(Wetness::Unknown, Wetness::from_raw),
            wind_speed: p.wind_vel,
            wind_dir: p.wind_dir,
            wind_relative,
        };

        // Track map.
        let track_id = info.weekend_info.track_id;
        if let Some(rec) = &mut self.recorder
            && !self.track_paths.contains_key(&track_id)
            && player_ix.is_some()
            && let Some(path) = rec.update(&RecorderInput {
                session_time: p.session_time,
                lap_completed: p.lap_completed,
                lap_dist_pct: p.lap_dist_pct,
                velocity_x: p.velocity_x,
                velocity_y: p.velocity_y,
                yaw: p.yaw,
                disturbed: p.on_pit_road || player_surface != TrackSurface::OnTrack,
            })
        {
            self.track_paths.insert(track_id, Arc::new(path.clone()));
            self.recorded_path = Some(path);
        }
        let path = self.track_paths.get(&track_id).cloned();
        let map_cars = (0..MAX_CARS)
            .filter_map(|ix| {
                let card = self.drivers[ix].as_ref()?;
                let pct = field.lap_dist_pct[ix];
                (card.is_competitor && field.track_surface[ix].is_in_world() && pct >= 0.0).then(
                    || MapCar {
                        car_ix: ix,
                        lap_dist_pct: pct,
                        position: field.position[ix],
                        car_number: card.car_number.clone(),
                        class_id: card.class_id,
                        class_colour: card.class_colour,
                        is_player: Some(ix) == player_ix,
                        on_pit_road: field.on_pit_road[ix],
                    },
                )
            })
            .collect();
        let track_map = TrackMapState {
            track_id,
            recording: if path.is_none() {
                self.recorder.as_ref().and_then(TrackRecorder::progress)
            } else {
                None
            },
            path,
            cars: map_cars,
            pit_box_pct: (pit_pct > 0.0).then_some(pit_pct),
        };

        // Input history: every sample at the sim rate, no gaps.
        let steering_max = p.steering_max.filter(|m| *m > 0.1).unwrap_or(PI * 1.5);
        self.inputs.push_back(InputSample {
            session_time: p.session_time,
            throttle: p.throttle.clamp(0.0, 1.0),
            brake: p.brake.clamp(0.0, 1.0),
            clutch: p.clutch.unwrap_or(0.0).clamp(0.0, 1.0),
            steering: (p.steering / steering_max).clamp(-1.0, 1.0),
            abs_active: p.abs_active,
        });
        while self
            .inputs
            .front()
            .is_some_and(|s| p.session_time - s.session_time > INPUT_HISTORY_S)
        {
            self.inputs.pop_front();
        }
        let inputs = Arc::new(InputHistory {
            samples: self.inputs.iter().copied().collect(),
        });

        // Car and shift lights.
        let di = &info.driver_info;
        let shift_points = ShiftPoints {
            first: di.driver_car_sl_first_rpm,
            shift: di.driver_car_sl_shift_rpm,
            last: di.driver_car_sl_last_rpm,
            blink: di.driver_car_sl_blink_rpm,
            redline: di.driver_car_red_line,
        };
        let (shift_state, shift_fraction) = shift_lights(p.rpm, &shift_points);
        let car = CarState {
            speed: p.speed,
            rpm: p.rpm,
            gear: p.gear,
            throttle: p.throttle,
            brake: p.brake,
            clutch: p.clutch,
            steering: p.steering,
            steering_max: p.steering_max,
            abs_active: p.abs_active,
            oil_temp: p.oil_temp,
            water_temp: p.water_temp,
            engine_warnings: p.engine_warnings,
            pit_limiter: p.engine_warnings & ENGINE_WARNING_PIT_LIMITER != 0,
            brake_bias: p.dc_brake_bias,
            abs: p.dc_abs,
            traction_control: p.dc_traction_control,
            traction_control2: p.dc_traction_control2,
            shift_points,
            shift_state,
            shift_fraction,
        };

        let session = SessionSummary {
            session_type,
            session_name: session_entry
                .map(|s| s.session_name.clone())
                .unwrap_or_default(),
            track_name: info.weekend_info.track_display_name.clone(),
            elapsed: p.session_time,
            remaining: p
                .session_time_remain
                .filter(|t| t.is_finite() && *t >= 0.0 && *t < UNLIMITED_TIME_S),
            laps_remaining: p.session_laps_remain.filter(|l| *l >= 0 && *l < 32_000),
            total_laps: session_entry.and_then(|s| s.session_laps),
            time_of_day: p.session_time_of_day,
            incidents: p.incidents,
            fastest_lap,
            air_temp: p.air_temp,
            track_temp: p.track_temp,
            player_class: player_row
                .map(|r| r.driver.class_name.clone())
                .unwrap_or_default(),
            car_count: standings.rows.iter().filter(|r| !r.disconnected).count(),
        };

        RaceSnapshot {
            seq: self.seq,
            connection,
            session_time: p.session_time,
            sim: SimState {
                is_on_track: p.is_on_track,
                is_in_garage: p.is_in_garage,
                is_spectating: p.is_replay_playing && !p.is_on_track,
            },
            car,
            inputs,
            lap,
            fuel,
            session,
            relative,
            standings,
            radar,
            flags: flag_state,
            pit,
            weather,
            track_map,
            vars: frame.vars.clone(),
            session_info: self.session.clone(),
            session_yaml: self.session_yaml.clone(),
            lap_crossings: self.lap_crossings,
            roster_revision: self.roster_revision,
            // The telemetry service stamps the wall clock; the model never reads it.
            local_clock: None,
        }
    }
}

/// Shift-light state and fill for an RPM.
pub fn shift_lights(rpm: f32, points: &ShiftPoints) -> (ShiftState, f32) {
    if points.is_known() {
        let fraction = ((rpm - points.first) / (points.last - points.first)).clamp(0.0, 1.0);
        let state = if points.blink > 0.0 && rpm >= points.blink {
            ShiftState::Blink
        } else if rpm >= points.shift {
            ShiftState::Shift
        } else if rpm >= points.first {
            ShiftState::Building
        } else {
            ShiftState::Off
        };
        (state, fraction)
    } else if points.redline > 0.0 {
        let fraction = (rpm / points.redline).clamp(0.0, 1.0);
        let state = if fraction >= 0.97 {
            ShiftState::Shift
        } else if fraction > 0.0 {
            ShiftState::Building
        } else {
            ShiftState::Off
        };
        (state, fraction)
    } else {
        (ShiftState::Off, 0.0)
    }
}

fn normalise_angle(a: f32) -> f32 {
    let mut a = a.rem_euclid(2.0 * PI);
    if a > PI {
        a -= 2.0 * PI;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_light_states() {
        let p = ShiftPoints {
            first: 5000.0,
            shift: 6800.0,
            last: 7000.0,
            blink: 7200.0,
            redline: 7300.0,
        };
        assert_eq!(shift_lights(3000.0, &p).0, ShiftState::Off);
        assert_eq!(shift_lights(6000.0, &p), (ShiftState::Building, 0.5));
        assert_eq!(shift_lights(6900.0, &p).0, ShiftState::Shift);
        assert_eq!(shift_lights(7250.0, &p), (ShiftState::Blink, 1.0));
        let none = ShiftPoints {
            redline: 8000.0,
            ..ShiftPoints::default()
        };
        assert_eq!(shift_lights(4000.0, &none), (ShiftState::Building, 0.5));
    }

    #[test]
    fn angles() {
        assert!((normalise_angle(3.0 * PI) - PI).abs() < 1e-5);
        assert!((normalise_angle(-0.5) + 0.5).abs() < 1e-5);
    }

    #[test]
    fn empty_engine_never_panics() {
        let mut engine = DerivationEngine::default();
        let snap = engine.process(&TelemetryFrame::default(), Connection::Waiting);
        assert_eq!(snap.seq, 1);
        assert!(snap.relative.is_empty());
    }
}
