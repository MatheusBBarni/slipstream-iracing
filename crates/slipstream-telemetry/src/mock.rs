//! A deterministic mock simulator: a timed MX-5-style race on a synthetic
//! circuit, with realistic inputs, lap times, fuel use, pit stops, cars
//! alongside, flags, a disconnected driver and a session restart.
//!
//! It powers preview data for offline layout editing (EDIT-05), the widget
//! gallery, golden snapshot tests and development on any OS. Everything is
//! derived from a seed: the same seed always yields the same frames.
//! All driver names are fictional.

use std::f32::consts::TAU;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use slipstream_model::input::{
    FieldFrame, PlayerFrame, TelemetryFrame, TrackSurface, VarCatalog, VarKind, VarMeta, VarTable,
};
use slipstream_model::session::SessionInfo;

use crate::source::{
    BoxFuture, SessionUpdate, SourceEvent, SourceKind, TelemetryError, TelemetrySource,
};

/// Track length in metres.
pub const TRACK_LENGTH_M: f32 = 3700.0;
/// Session length of the mock race.
pub const RACE_LENGTH_S: f64 = 1800.0;
const TICK_HZ: f64 = 60.0;
const PROFILE_SAMPLES: usize = 2000;
const PIT_ENTRY_PCT: f32 = 0.955;
const PIT_BOX_PCT: f32 = 0.02;
const PIT_EXIT_PCT: f32 = 0.07;
const PIT_LIMIT_MS: f32 = 60.0 / 3.6;
const PIT_STOP_S: f64 = 22.0;
const FUEL_PER_LAP_L: f32 = 0.81;
const PLAYER_IX: usize = 1;
const DISCONNECTED_IX: usize = 13;
const CAR_COUNT: usize = 14;
const CHECKERED_HOLD_S: f64 = 30.0;

const FIRST_NAMES: [&str; 14] = [
    "Pace", "Robin", "Avery", "Jordan", "Casey", "Morgan", "Quinn", "Riley", "Jamie", "Taylor",
    "Drew", "Blake", "Sasha", "Charlie",
];
const LAST_NAMES: [&str; 14] = [
    "Car",
    "Calder",
    "Marlow",
    "Okafor",
    "Lindqvist",
    "Ferreira",
    "Novak",
    "Haddad",
    "van Rijn",
    "Moreau",
    "Kowalski",
    "Tanaka",
    "Brennan",
    "Ostrowski",
];
const LICENCES: [(&str, u32); 5] = [
    ("A 4.40", 0x0153db),
    ("B 3.20", 0x00c702),
    ("C 2.60", 0xfeec04),
    ("D 3.40", 0xfc8a27),
    ("R 2.70", 0xfc0706),
];

/// Small deterministic PRNG (xorshift64*), so the mock needs no dependency.
#[derive(Debug, Clone)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `lo..hi`.
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }
}

/// The synthetic circuit: positions, curvature and a speed profile, all
/// indexed by lap fraction.
#[derive(Debug, Clone)]
struct Circuit {
    #[expect(dead_code, reason = "not read yet; kept for the track-map outline")]
    xy: Vec<(f32, f32)>,
    heading: Vec<f32>,
    curvature: Vec<f32>,
    speed: Vec<f32>,
    /// Cumulative reference time at each sample, seconds.
    time: Vec<f32>,
    lap_time: f32,
}

impl Circuit {
    fn new() -> Self {
        // A closed parametric outline, reparametrised by arc length.
        let raw: Vec<(f32, f32)> = (0..PROFILE_SAMPLES * 4)
            .map(|i| {
                let t = i as f32 / (PROFILE_SAMPLES * 4) as f32 * TAU;
                (
                    t.cos() + 0.30 * (2.0 * t).cos() - 0.10 * (3.0 * t).sin(),
                    0.55 * t.sin() - 0.18 * (2.0 * t).sin() + 0.08 * (3.0 * t).cos(),
                )
            })
            .collect();
        let mut cumulative = vec![0.0f32; raw.len() + 1];
        for i in 0..raw.len() {
            let (a, b) = (raw[i], raw[(i + 1) % raw.len()]);
            cumulative[i + 1] = cumulative[i] + ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        }
        let total = cumulative[raw.len()].max(1e-6);
        let scale = TRACK_LENGTH_M / total;
        let mut xy = Vec::with_capacity(PROFILE_SAMPLES);
        let mut k = 0;
        for s in 0..PROFILE_SAMPLES {
            let target = s as f32 / PROFILE_SAMPLES as f32 * total;
            while k + 1 < raw.len() && cumulative[k + 1] < target {
                k += 1;
            }
            let seg = (cumulative[k + 1] - cumulative[k]).max(1e-9);
            let t = (target - cumulative[k]) / seg;
            let (a, b) = (raw[k], raw[(k + 1) % raw.len()]);
            xy.push((
                (a.0 + (b.0 - a.0) * t) * scale,
                (a.1 + (b.1 - a.1) * t) * scale,
            ));
        }
        let n = xy.len();
        let ds = TRACK_LENGTH_M / n as f32;
        let heading: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b) = (xy[(i + n - 1) % n], xy[(i + 1) % n]);
                (b.1 - a.1).atan2(b.0 - a.0)
            })
            .collect();
        let curvature: Vec<f32> = (0..n)
            .map(|i| {
                let mut d = heading[(i + 1) % n] - heading[(i + n - 1) % n];
                while d > std::f32::consts::PI {
                    d -= TAU;
                }
                while d < -std::f32::consts::PI {
                    d += TAU;
                }
                d / (2.0 * ds)
            })
            .collect();
        // Speed profile: lateral grip limit, then acceleration and braking limits.
        let (a_lat, v_max, accel, brake) = (13.0f32, 52.0f32, 3.2f32, 9.5f32);
        let mut speed: Vec<f32> = curvature
            .iter()
            .map(|k| (a_lat / k.abs().max(1e-4)).sqrt().min(v_max))
            .collect();
        for _ in 0..2 {
            for i in 0..n {
                let prev = speed[(i + n - 1) % n];
                speed[i] = speed[i].min((prev * prev + 2.0 * accel * ds).sqrt());
            }
            for i in (0..n).rev() {
                let next = speed[(i + 1) % n];
                speed[i] = speed[i].min((next * next + 2.0 * brake * ds).sqrt());
            }
        }
        let mut time = vec![0.0f32; n + 1];
        for i in 0..n {
            time[i + 1] = time[i] + ds / speed[i].max(1.0);
        }
        let lap_time = time[n];
        time.truncate(n);
        Self {
            xy,
            heading,
            curvature,
            speed,
            time,
            lap_time,
        }
    }

    fn index(&self, pct: f32) -> usize {
        ((pct.rem_euclid(1.0) * self.speed.len() as f32) as usize).min(self.speed.len() - 1)
    }

    fn speed_at(&self, pct: f32) -> f32 {
        self.speed[self.index(pct)]
    }

    fn time_at(&self, pct: f32) -> f32 {
        self.time[self.index(pct)]
    }
}

#[derive(Debug, Clone)]
struct MockCar {
    /// Laps travelled (continuous).
    dist: f64,
    /// Lap time multiplier (1.0 = reference pace).
    pace: f32,
    lap_pace: f32,
    lap_start: f64,
    last_lap: Option<f32>,
    best_lap: Option<f32>,
    pit_lap: Option<i32>,
    pit_stop_until: Option<f64>,
    on_pit_road: bool,
    in_stall: bool,
}

/// The mock simulator state. Step it with [`MockSim::step`].
#[derive(Debug, Clone)]
pub struct MockSim {
    seed: u64,
    rng: Rng,
    circuit: Arc<Circuit>,
    cars: Vec<MockCar>,
    time: f64,
    session_unique_id: i32,
    checkered_at: Option<f64>,
    fuel: f32,
    incidents: i32,
    catalog: Arc<VarCatalog>,
    yaml: Arc<str>,
    info: Arc<SessionInfo>,
    prev_speed: f32,
    tick: i32,
}

impl MockSim {
    pub fn new(seed: u64) -> Self {
        let circuit = Arc::new(Circuit::new());
        let mut sim = Self {
            seed,
            rng: Rng::new(seed),
            cars: Vec::new(),
            time: 0.0,
            session_unique_id: 1,
            checkered_at: None,
            fuel: 0.0,
            incidents: 0,
            catalog: Arc::new(build_catalog()),
            yaml: Arc::from(""),
            info: Arc::new(SessionInfo::default()),
            prev_speed: 0.0,
            tick: 0,
            circuit,
        };
        sim.start_session();
        sim
    }

    fn start_session(&mut self) {
        self.time = 0.0;
        self.checkered_at = None;
        self.fuel = 21.2;
        self.incidents = 0;
        let mut cars = Vec::with_capacity(CAR_COUNT);
        for ix in 0..CAR_COUNT {
            let grid = ix.saturating_sub(1) as f64;
            let pace = if ix == PLAYER_IX {
                1.0
            } else {
                self.rng.range(0.985, 1.035)
            };
            let pit_lap = (ix % 4 == 2).then(|| 6 + (ix as i32 % 5));
            cars.push(MockCar {
                // Rolling start: cars strung out behind the line, on lap 0.
                dist: 1.0 - 0.004 * (grid + 1.0),
                pace,
                lap_pace: pace,
                lap_start: 0.0,
                last_lap: None,
                best_lap: None,
                pit_lap,
                pit_stop_until: None,
                on_pit_road: false,
                in_stall: false,
            });
        }
        self.cars = cars;
        self.yaml = Arc::from(self.build_yaml());
        self.info = Arc::new(SessionInfo::from_yaml(&self.yaml).unwrap_or_default());
    }

    /// The current session YAML.
    pub fn session(&self) -> SessionUpdate {
        SessionUpdate {
            info: self.info.clone(),
            raw: self.yaml.clone(),
            revision: self.session_unique_id,
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn session_time(&self) -> f64 {
        self.time
    }

    /// Advances one tick (1/60 s) and returns the frame, plus a session
    /// update when the session restarted.
    pub fn step(&mut self) -> (TelemetryFrame, Option<SessionUpdate>) {
        let dt = 1.0 / TICK_HZ;
        self.time += dt;
        self.tick = self.tick.wrapping_add(1);
        let mut restarted = None;

        if let Some(at) = self.checkered_at
            && self.time - at > CHECKERED_HOLD_S
        {
            self.session_unique_id += 1;
            self.start_session();
            restarted = Some(self.session());
        }

        let lap_time = self.circuit.lap_time;
        for ix in 0..CAR_COUNT {
            if ix == 0 || ix == DISCONNECTED_IX {
                continue;
            }
            let circuit = self.circuit.clone();
            let noise = self.rng.range(0.997, 1.003);
            let time = self.time;
            let car = &mut self.cars[ix];
            let pct = car.dist.rem_euclid(1.0) as f32;
            let lap = car.dist.floor() as i32;

            // Pit stop state machine for AI cars.
            if let Some(until) = car.pit_stop_until {
                car.in_stall = true;
                if time >= until {
                    car.pit_stop_until = None;
                    car.in_stall = false;
                    car.pit_lap = None;
                }
                continue;
            }
            let pitting = car.pit_lap.is_some_and(|pl| lap + 1 >= pl);
            car.on_pit_road = pitting && (pct >= PIT_ENTRY_PCT || pct < PIT_BOX_PCT)
                || (car.pit_lap.is_none() && car.on_pit_road && pct < PIT_EXIT_PCT);
            let mut v = circuit.speed_at(pct) / car.lap_pace;
            if car.on_pit_road {
                v = v.min(PIT_LIMIT_MS);
            }
            let before = car.dist;
            car.dist += f64::from(v) * dt / f64::from(TRACK_LENGTH_M);
            if pitting
                && before.rem_euclid(1.0) < f64::from(PIT_BOX_PCT)
                && car.dist.rem_euclid(1.0) >= f64::from(PIT_BOX_PCT)
            {
                car.pit_stop_until = Some(time + PIT_STOP_S);
            }
            if car.dist.floor() > before.floor() {
                let lap_t = (time - car.lap_start) as f32;
                if before >= 1.0 {
                    car.last_lap = Some(lap_t);
                    if !car.on_pit_road && car.best_lap.is_none_or(|b| lap_t < b) {
                        car.best_lap = Some(lap_t);
                    }
                }
                car.lap_start = time;
                car.lap_pace = car.pace * noise;
            }
        }

        // Leader crossing after time expired: chequered flag.
        let remain = RACE_LENGTH_S - self.time;
        if remain <= 0.0 && self.checkered_at.is_none() {
            let leader_crossed = self
                .cars
                .iter()
                .enumerate()
                .filter(|(ix, _)| *ix != 0 && *ix != DISCONNECTED_IX)
                .any(|(_, c)| c.lap_start >= RACE_LENGTH_S);
            if leader_crossed {
                self.checkered_at = Some(self.time);
            }
        }

        let frame = self.build_frame(lap_time);
        (frame, restarted)
    }

    fn build_frame(&mut self, lap_time: f32) -> TelemetryFrame {
        let c = self.circuit.clone();
        let me = self.cars[PLAYER_IX].clone();
        let pct = me.dist.rem_euclid(1.0) as f32;
        let lap_completed = me.dist.floor() as i32;
        let speed = c.speed_at(pct) / me.lap_pace;
        let accel = (speed - self.prev_speed) * TICK_HZ as f32;
        self.prev_speed = speed;
        let (throttle, brake) = if accel < -1.5 {
            (0.0, (-accel / 9.5).clamp(0.2, 1.0))
        } else if accel > 0.3 {
            (1.0, 0.0)
        } else {
            (0.55 + 0.4 * (speed / 52.0), 0.0)
        };
        let gear = match speed {
            s if s < 12.0 => 1,
            s if s < 20.0 => 2,
            s if s < 28.0 => 3,
            s if s < 36.0 => 4,
            s if s < 44.0 => 5,
            _ => 6,
        };
        let band = [
            (0.0, 12.0),
            (12.0, 20.0),
            (20.0, 28.0),
            (28.0, 36.0),
            (36.0, 44.0),
            (44.0, 54.0),
        ];
        let (lo, hi) = band[(gear - 1) as usize];
        let rpm = 3500.0 + (speed - lo) / (hi - lo) * 3800.0;
        let curvature = c.curvature[c.index(pct)];
        let steering = (curvature * 2.4 * 15.0).clamp(-7.0, 7.0);

        // Fuel.
        let fuel_use = FUEL_PER_LAP_L / lap_time * 3600.0 * 0.75 * (0.4 + 0.6 * throttle);
        // Fuel burns in proportion to distance, so every clean lap uses the same.
        self.fuel = (self.fuel - FUEL_PER_LAP_L * speed / TICK_HZ as f32 / TRACK_LENGTH_M).max(0.0);

        // Deltas: elapsed lap time against the best lap scaled along the reference.
        let elapsed = (self.time - me.lap_start) as f32;
        let ref_frac = c.time_at(pct) / c.lap_time;
        let delta_to = |reference: Option<f32>| reference.map(|r| elapsed - r * ref_frac);
        let session_best = self
            .cars
            .iter()
            .filter_map(|car| car.best_lap)
            .min_by(|a, b| a.total_cmp(b));

        // Field arrays.
        let mut field = FieldFrame::default();
        let mut order: Vec<usize> = (1..CAR_COUNT).filter(|ix| *ix != DISCONNECTED_IX).collect();
        order.sort_by(|a, b| self.cars[*b].dist.total_cmp(&self.cars[*a].dist));
        let leader_dist = order.first().map_or(0.0, |ix| self.cars[*ix].dist);
        let started = self.time > 1.0;
        for (ix, car) in self.cars.iter().enumerate() {
            if ix == DISCONNECTED_IX {
                continue;
            }
            let cpct = car.dist.rem_euclid(1.0) as f32;
            field.lap[ix] = car.dist.floor() as i32 + 1;
            field.lap_completed[ix] = car.dist.floor() as i32;
            field.lap_dist_pct[ix] = cpct;
            field.est_time[ix] = c.time_at(cpct) * car.pace;
            field.last_lap_time[ix] = car.last_lap.unwrap_or(-1.0);
            field.best_lap_time[ix] = car.best_lap.unwrap_or(-1.0);
            field.on_pit_road[ix] = car.on_pit_road || car.in_stall;
            field.track_surface[ix] = if car.in_stall {
                TrackSurface::InPitStall
            } else if car.on_pit_road {
                TrackSurface::ApproachingPits
            } else {
                TrackSurface::OnTrack
            };
            if ix != 0 && started {
                let rank = order
                    .iter()
                    .position(|o| *o == ix)
                    .map_or(0, |r| r as i32 + 1);
                field.position[ix] = rank;
                field.class_position[ix] = rank;
                field.f2_time[ix] = ((leader_dist - car.dist) * f64::from(lap_time)) as f32;
            }
        }
        // The pace car sits in the pit lane.
        field.lap_dist_pct[0] = PIT_BOX_PCT;
        field.track_surface[0] = TrackSurface::InPitStall;

        // Cars alongside: within 6 m, side by car index parity.
        let (mut left, mut right) = (0u8, 0u8);
        for (ix, car) in self.cars.iter().enumerate() {
            if ix == PLAYER_IX
                || ix == 0
                || ix == DISCONNECTED_IX
                || car.on_pit_road
                || car.in_stall
            {
                continue;
            }
            let mut d = car.dist.rem_euclid(1.0) as f32 - pct;
            d -= d.round();
            if (d * TRACK_LENGTH_M).abs() < 6.0 {
                if ix % 2 == 0 {
                    left += 1;
                } else {
                    right += 1;
                }
            }
        }
        let car_left_right = match (left.min(2), right.min(2)) {
            (0, 0) => 1,
            (1, 0) => 2,
            (0, 1) => 3,
            (2, 0) => 5,
            (0, 2) => 6,
            _ => 4,
        };

        // Flags.
        let remain = RACE_LENGTH_S - self.time;
        let mut flags = slipstream_model::flags::bits::GREEN;
        let cycle = self.time % 170.0;
        if (120.0..128.0).contains(&cycle) {
            flags |= slipstream_model::flags::bits::YELLOW;
        }
        if remain <= 0.0 && self.checkered_at.is_none() {
            flags |= slipstream_model::flags::bits::WHITE;
        }
        if self.checkered_at.is_some() {
            flags = slipstream_model::flags::bits::CHECKERED;
        }
        let lapping_behind = self.cars.iter().enumerate().any(|(ix, car)| {
            if ix == PLAYER_IX || ix == 0 || ix == DISCONNECTED_IX {
                return false;
            }
            let mut d = car.dist.rem_euclid(1.0) as f32 - pct;
            d -= d.round();
            car.dist > me.dist + 0.5 && (-0.015..0.0).contains(&d)
        });
        if lapping_behind {
            flags |= slipstream_model::flags::bits::BLUE;
        }

        let heading = c.heading[c.index(pct)];
        let mut player = PlayerFrame::default();
        player.session_time = self.time;
        player.session_tick = self.tick;
        player.session_num = 0;
        player.session_unique_id = self.session_unique_id;
        player.session_time_remain = Some(remain.max(0.0));
        player.session_laps_remain = Some(32_767);
        player.session_state = 4;
        player.session_flags = flags;
        player.session_time_of_day = Some(12.0 * 3600.0 + 36.0 * 60.0 + self.time as f32);
        player.session_info_update = self.session_unique_id;
        player.is_on_track = true;
        player.is_on_track_car = true;
        player.on_pit_road = false;
        player.incidents = Some(self.incidents);
        player.pit_sv_status = Some(0);
        player.car_left_right = car_left_right;
        player.tire_sets_used = Some(1);
        player.throttle = throttle;
        player.brake = brake;
        player.clutch = Some(0.0);
        player.steering = steering;
        player.steering_max = Some(7.85);
        player.abs_active = brake > 0.9;
        player.speed = speed;
        player.rpm = rpm;
        player.gear = gear;
        player.oil_temp = Some(96.0);
        player.water_temp = Some(88.0);
        player.engine_warnings = 0;
        player.dc_brake_bias = Some(52.5);
        player.dc_abs = Some(0.0);
        player.dc_traction_control = Some(0.0);
        player.dc_traction_control2 = Some(0.0);
        player.lap = lap_completed + 1;
        player.lap_completed = lap_completed;
        player.lap_dist_pct = pct;
        player.lap_current_lap_time = elapsed;
        player.lap_last_lap_time = me.last_lap;
        player.lap_best_lap_time = me.best_lap;
        player.lap_delta_to_best = delta_to(me.best_lap);
        player.lap_delta_to_best_ok = me.best_lap.is_some();
        player.lap_delta_to_session_best = delta_to(session_best);
        player.lap_delta_to_session_best_ok = session_best.is_some();
        player.lap_delta_to_optimal = delta_to(me.best_lap.map(|b| b - 0.25));
        player.lap_delta_to_optimal_ok = me.best_lap.is_some();
        player.lap_delta_to_last = delta_to(me.last_lap);
        player.lap_delta_to_last_ok = me.last_lap.is_some();
        player.fuel_level = Some(self.fuel);
        player.fuel_level_pct = Some(self.fuel / 45.0);
        player.fuel_use_per_hour = Some(fuel_use);
        player.air_temp = Some(21.0);
        player.track_temp = Some(31.0);
        player.relative_humidity = Some(0.55);
        player.precipitation = Some(0.0);
        player.track_wetness = Some(1);
        player.wind_vel = Some(3.2);
        player.wind_dir = Some(1.2);
        player.yaw_north = Some(heading);
        player.velocity_x = Some(speed);
        player.velocity_y = Some(0.0);
        player.yaw = Some(heading);

        let values = self.var_values(&player, pct);
        let vars = VarTable::new(self.catalog.clone(), values);
        TelemetryFrame::new(player, field, vars)
    }

    fn var_values(&self, p: &PlayerFrame, pct: f32) -> Vec<f64> {
        let o = |v: Option<f32>| v.map_or(f64::NAN, f64::from);
        let b = |v: bool| f64::from(u8::from(v));
        vec![
            p.session_time,
            o(p.session_time_remain.map(|t| t as f32)),
            f64::from(p.session_flags),
            f64::from(p.speed),
            f64::from(p.rpm),
            f64::from(p.gear),
            f64::from(p.throttle),
            f64::from(p.brake),
            o(p.clutch),
            f64::from(p.steering),
            b(p.abs_active),
            f64::from(p.lap),
            f64::from(p.lap_completed),
            f64::from(pct),
            f64::from(p.lap_current_lap_time),
            o(p.lap_last_lap_time),
            o(p.lap_best_lap_time),
            o(p.lap_delta_to_best),
            o(p.fuel_level),
            o(p.fuel_level_pct),
            o(p.fuel_use_per_hour),
            o(p.oil_temp),
            o(p.water_temp),
            o(p.dc_brake_bias),
            o(p.dc_abs),
            o(p.dc_traction_control),
            o(p.dc_traction_control2),
            0.0,
            95.0,
            o(p.air_temp),
            o(p.track_temp),
            f64::from(p.car_left_right),
            b(p.is_on_track),
            b(p.on_pit_road),
            o(p.incidents.map(|i| i as f32)),
        ]
    }

    fn build_yaml(&mut self) -> String {
        let mut y = String::with_capacity(8192);
        let _ = writeln!(y, "---");
        let _ = writeln!(y, "WeekendInfo:");
        let _ = writeln!(y, " TrackName: slipstream ring");
        let _ = writeln!(y, " TrackID: 9001");
        let _ = writeln!(y, " TrackLength: {:.2} km", TRACK_LENGTH_M / 1000.0);
        let _ = writeln!(y, " TrackDisplayName: Slipstream Ring");
        let _ = writeln!(y, " TrackConfigName: Grand Prix");
        let _ = writeln!(y, " TrackPitSpeedLimit: 60.00 kph");
        let _ = writeln!(y, " EventType: Race");
        let _ = writeln!(y, " NumCarClasses: 1");
        let _ = writeln!(y, "DriverInfo:");
        let _ = writeln!(y, " DriverCarIdx: {PLAYER_IX}");
        let _ = writeln!(y, " PaceCarIdx: 0");
        let _ = writeln!(y, " DriverCarRedLine: 7300.000");
        let _ = writeln!(y, " DriverCarSLFirstRPM: 5500.000");
        let _ = writeln!(y, " DriverCarSLShiftRPM: 6800.000");
        let _ = writeln!(y, " DriverCarSLLastRPM: 7000.000");
        let _ = writeln!(y, " DriverCarSLBlinkRPM: 7200.000");
        let _ = writeln!(y, " DriverCarFuelMaxLtr: 45.000");
        let _ = writeln!(y, " DriverCarMaxFuelPct: 1.000");
        let _ = writeln!(y, " DriverCarFuelKgPerLtr: 0.750");
        let _ = writeln!(y, " DriverCarEstLapTime: {:.4}", self.circuit.lap_time);
        let _ = writeln!(y, " DriverPitTrkPct: {PIT_BOX_PCT:.4}");
        let _ = writeln!(y, " Drivers:");
        for ix in 0..CAR_COUNT {
            let (lic, lic_color) = LICENCES[ix % LICENCES.len()];
            let irating = 900 + ((ix * 377) % 1700) as i32;
            let _ = writeln!(y, " - CarIdx: {ix}");
            let _ = writeln!(y, "   UserName: {} {}", FIRST_NAMES[ix], LAST_NAMES[ix]);
            let _ = writeln!(y, "   UserID: {}", 100_000 + ix);
            let _ = writeln!(
                y,
                "   CarNumber: \"{}\"",
                if ix == 0 { 0 } else { (ix * 7) % 40 + 1 }
            );
            let _ = writeln!(y, "   CarPath: mx5 mx52016");
            let _ = writeln!(y, "   CarID: 67");
            let _ = writeln!(y, "   CarClassID: 74");
            let _ = writeln!(y, "   CarScreenName: Global Mazda MX-5 Cup");
            let _ = writeln!(y, "   CarScreenNameShort: MX-5 Cup");
            let _ = writeln!(y, "   CarClassShortName: MX5 Cup");
            let _ = writeln!(y, "   CarClassColor: 0xffda59");
            let _ = writeln!(y, "   CarClassEstLapTime: {:.4}", self.circuit.lap_time);
            let _ = writeln!(y, "   CarIsPaceCar: {}", u8::from(ix == 0));
            let _ = writeln!(y, "   CarIsAI: 0");
            let _ = writeln!(y, "   IsSpectator: 0");
            let _ = writeln!(y, "   IRating: {irating}");
            let _ = writeln!(y, "   LicString: {lic}");
            let _ = writeln!(y, "   LicColor: 0x{lic_color:06x}");
            let _ = writeln!(y, "   CurDriverIncidentCount: 0");
        }
        let _ = writeln!(y, "SessionInfo:");
        let _ = writeln!(y, " Sessions:");
        let _ = writeln!(y, " - SessionNum: 0");
        let _ = writeln!(y, "   SessionLaps: unlimited");
        let _ = writeln!(y, "   SessionTime: {RACE_LENGTH_S:.4} sec");
        let _ = writeln!(y, "   SessionType: Race");
        let _ = writeln!(y, "   SessionName: RACE");
        let _ = writeln!(y, "   ResultsPositions:");
        y
    }
}

fn build_catalog() -> VarCatalog {
    use VarKind::{Bitfield, Bool, Double, Float, Int};
    let v = |name: &str, unit: &str, kind: VarKind, desc: &str| {
        VarMeta::new(name, unit, kind).with_description(desc)
    };
    VarCatalog::new(vec![
        v("SessionTime", "s", Double, "Seconds since session start"),
        v(
            "SessionTimeRemain",
            "s",
            Double,
            "Seconds left till session ends",
        ),
        v("SessionFlags", "irsdk_Flags", Bitfield, "Session flags"),
        v("Speed", "m/s", Float, "GPS vehicle speed"),
        v("RPM", "revs/min", Float, "Engine rpm"),
        v("Gear", "", Int, "-1=reverse 0=neutral 1..n=current gear"),
        v("Throttle", "%", Float, "0=off throttle to 1=full throttle"),
        v("Brake", "%", Float, "0=brake released to 1=max pedal force"),
        v("Clutch", "%", Float, "0=disengaged to 1=fully engaged"),
        v("SteeringWheelAngle", "rad", Float, "Steering wheel angle"),
        v(
            "BrakeABSactive",
            "",
            Bool,
            "true if abs is currently reducing brake force pressure",
        ),
        v("Lap", "", Int, "Laps started count"),
        v("LapCompleted", "", Int, "Laps completed count"),
        v("LapDistPct", "%", Float, "Percentage distance around lap"),
        v(
            "LapCurrentLapTime",
            "s",
            Float,
            "Estimate of players current lap time",
        ),
        v("LapLastLapTime", "s", Float, "Players last lap time"),
        v("LapBestLapTime", "s", Float, "Players best lap time"),
        v("LapDeltaToBestLap", "s", Float, "Delta time for best lap"),
        v("FuelLevel", "l", Float, "Liters of fuel remaining"),
        v("FuelLevelPct", "%", Float, "Percent fuel remaining"),
        v(
            "FuelUsePerHour",
            "kg/h",
            Float,
            "Engine fuel used instantaneous",
        ),
        v("OilTemp", "C", Float, "Engine oil temperature"),
        v("WaterTemp", "C", Float, "Engine coolant temp"),
        v("dcBrakeBias", "", Float, "In car brake bias adjustment"),
        v("dcABS", "", Float, "In car abs adjustment"),
        v(
            "dcTractionControl",
            "",
            Float,
            "In car traction control adjustment",
        ),
        v(
            "dcTractionControl2",
            "",
            Float,
            "In car traction control 2 adjustment",
        ),
        v("dcFuelMixture", "", Float, "In car fuel mixture adjustment"),
        v(
            "dcThrottleShape",
            "",
            Float,
            "In car throttle shape adjustment",
        ),
        v(
            "AirTemp",
            "C",
            Float,
            "Temperature of air at start/finish line",
        ),
        v(
            "TrackTempCrew",
            "C",
            Float,
            "Temperature of track measured by crew around track",
        ),
        v(
            "CarLeftRight",
            "irsdk_CarLeftRight",
            Int,
            "Notify if car is to the left or right of driver",
        ),
        v(
            "IsOnTrack",
            "",
            Bool,
            "1=Car on track physics running with player in car",
        ),
        v(
            "OnPitRoad",
            "",
            Bool,
            "Is the player car on pit road between the cones",
        ),
        v(
            "PlayerCarMyIncidentCount",
            "",
            Int,
            "Players own incident count for this session",
        ),
    ])
}

/// The mock as a [`TelemetrySource`], paced in real time by tokio.
#[derive(Debug)]
pub struct MockSource {
    sim: MockSim,
    sent_session: bool,
    next_tick: Option<tokio::time::Instant>,
}

impl MockSource {
    pub fn new(seed: u64) -> Self {
        Self {
            sim: MockSim::new(seed),
            sent_session: false,
            next_tick: None,
        }
    }
}

impl TelemetrySource for MockSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Mock
    }

    fn next_event(&mut self) -> BoxFuture<'_, Result<Option<SourceEvent>, TelemetryError>> {
        Box::pin(async move {
            if !self.sent_session {
                self.sent_session = true;
                return Ok(Some(SourceEvent::Session(self.sim.session())));
            }
            let period = Duration::from_secs_f64(1.0 / TICK_HZ);
            let now = tokio::time::Instant::now();
            let due = self.next_tick.unwrap_or(now);
            if due > now {
                tokio::time::sleep_until(due).await;
            }
            // Never try to catch up more than a few frames after a stall.
            self.next_tick = Some(due.max(now - period * 3) + period);
            let (frame, restarted) = self.sim.step();
            if let Some(update) = restarted {
                // Re-sent before the next frame; this frame is dropped.
                return Ok(Some(SourceEvent::Session(update)));
            }
            Ok(Some(SourceEvent::Frame(Box::new(frame))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::DerivationEngine;
    use slipstream_model::snapshot::Connection;

    fn run(seconds: f64) -> (MockSim, DerivationEngine, slipstream_model::RaceSnapshot) {
        let mut sim = MockSim::new(7);
        let mut engine = DerivationEngine::default();
        let s = sim.session();
        engine.set_session(s.info, Some(s.raw));
        let mut snap = None;
        while sim.session_time() < seconds {
            let (frame, restart) = sim.step();
            if let Some(s) = restart {
                engine.set_session(s.info, Some(s.raw));
            }
            snap = Some(engine.process(&frame, Connection::Preview));
        }
        let snap = snap.unwrap_or_default();
        (sim, engine, snap)
    }

    #[test]
    fn session_yaml_parses_with_every_driver() {
        let sim = MockSim::new(1);
        let info = sim.session().info;
        assert_eq!(info.driver_info.drivers.len(), CAR_COUNT);
        assert_eq!(info.player_car_ix(), Some(PLAYER_IX));
        assert_eq!(info.weekend_info.track_id, 9001);
        assert!(info.driver_info.driver_car_est_lap_time > 60.0);
    }

    #[test]
    fn is_deterministic() {
        let mut a = MockSim::new(3);
        let mut b = MockSim::new(3);
        for _ in 0..600 {
            let (fa, _) = a.step();
            let (fb, _) = b.step();
            assert_eq!(fa.player, fb.player);
            assert_eq!(fa.field, fb.field);
        }
    }

    #[test]
    fn a_race_produces_full_snapshots() {
        let (_, mut engine, snap) = run(600.0);
        assert_eq!(
            snap.standings.rows.len(),
            CAR_COUNT - 1,
            "pace car excluded"
        );
        assert!(snap.standings.rows.iter().any(|r| r.disconnected));
        assert!(snap.relative.iter().any(|r| r.is_player));
        assert!(snap.lap.best.is_some());
        assert!(snap.fuel.per_lap.is_some());
        assert!(!snap.fuel.per_lap_is_estimate, "clean laps were recorded");
        let per_lap = snap.fuel.per_lap.unwrap_or_default();
        assert!(
            (per_lap - FUEL_PER_LAP_L).abs() < 0.1,
            "fuel per lap {per_lap}"
        );
        assert!(
            snap.track_map.path.is_some(),
            "track path recorded from the first clean lap"
        );
        assert!(engine.take_recorded_path().is_some());
        assert!(snap.inputs.samples.len() > 800);
        assert!(snap.session.fastest_lap.is_some());
        assert_eq!(snap.metric("Speed").map(|v| v as f32), Some(snap.car.speed));
    }

    #[test]
    fn session_restarts_after_the_chequered_flag() {
        let mut sim = MockSim::new(5);
        let mut restarted = false;
        while sim.session_time() < RACE_LENGTH_S + 200.0 && !restarted {
            restarted = sim.step().1.is_some();
        }
        assert!(restarted);
        assert!(sim.session_time() < 1.0);
    }

    #[tokio::test(start_paused = true)]
    async fn source_sends_session_first_then_paced_frames() {
        let mut source = MockSource::new(1);
        let first = source.next_event().await;
        assert!(matches!(first, Ok(Some(SourceEvent::Session(_)))));
        let start = tokio::time::Instant::now();
        for _ in 0..60 {
            let event = source.next_event().await;
            assert!(matches!(event, Ok(Some(SourceEvent::Frame(_)))));
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed >= Duration::from_millis(970) && elapsed <= Duration::from_millis(1020),
            "{elapsed:?}"
        );
    }
}
