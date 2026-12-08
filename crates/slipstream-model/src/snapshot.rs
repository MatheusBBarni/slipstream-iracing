//! `RaceSnapshot`: the immutable, derived state published once per frame.
//!
//! Widgets are pure views of `(snapshot, settings)`; everything they show is
//! computed here or in the engine, never in a view (CLAUDE.md).

use std::sync::Arc;

use crate::flags::Flag;
use crate::input::VarTable;
use crate::relative::RelativeRow;
use crate::session::{DriverEntry, SessionInfo, SessionType};
use crate::track_map::TrackPath;

/// How the app is connected, for the PLAT-04 status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum Connection {
    /// No sim, no replay: waiting for iRacing.
    #[default]
    Waiting,
    Live,
    Replay,
    /// Sample data, for offline layout editing (EDIT-05).
    Preview,
}

impl Connection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting for iRacing",
            Self::Live => "Connected",
            Self::Replay => "Replay",
            Self::Preview => "Preview data",
        }
    }
}

/// Everything about a driver that comes from the session YAML, built once
/// per session update and shared by reference.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DriverCard {
    pub car_ix: usize,
    pub name: String,
    /// `M. Hayward` style.
    pub short_name: String,
    pub car_number: String,
    pub user_id: i32,
    pub team_name: String,
    pub licence_class: String,
    pub safety_rating: String,
    pub licence_colour: u32,
    pub irating: i32,
    pub class_id: i32,
    pub class_name: String,
    pub class_colour: u32,
    pub car_name: String,
    /// Manufacturer text badge, e.g. `MZD`.
    pub brand: String,
    pub car_path: String,
    pub is_competitor: bool,
    pub is_ai: bool,
    pub incidents: i32,
}

impl DriverCard {
    pub fn from_entry(entry: &DriverEntry, car_ix: usize) -> Self {
        Self {
            car_ix,
            name: entry.user_name.clone(),
            short_name: short_name(&entry.user_name),
            car_number: entry.car_number.clone(),
            user_id: entry.user_id,
            team_name: entry.team_name.clone(),
            licence_class: entry.licence_class().to_owned(),
            safety_rating: entry.safety_rating().to_owned(),
            licence_colour: entry.lic_color,
            irating: entry.i_rating,
            class_id: entry.car_class_id,
            class_name: if entry.car_class_short_name.is_empty() {
                entry.car_screen_name_short.clone()
            } else {
                entry.car_class_short_name.clone()
            },
            class_colour: entry.car_class_color,
            car_name: entry.car_screen_name_short.clone(),
            brand: crate::brand::badge(&entry.car_screen_name, &entry.car_path),
            car_path: entry.car_path.clone(),
            is_competitor: entry.is_competitor(),
            is_ai: entry.car_is_ai != 0,
            incidents: entry.cur_driver_incident_count,
        }
    }

    #[cfg(test)]
    pub fn test_card(car_ix: usize) -> Self {
        Self {
            car_ix,
            name: format!("Driver {car_ix}"),
            short_name: format!("D. {car_ix}"),
            car_number: car_ix.to_string(),
            user_id: car_ix as i32,
            team_name: String::new(),
            licence_class: "A".into(),
            safety_rating: "4.00".into(),
            licence_colour: 0x0153db,
            irating: 1500,
            class_id: 1,
            class_name: "MX5".into(),
            class_colour: 0xffda59,
            car_name: "MX-5".into(),
            brand: "MZD".into(),
            car_path: "mx5".into(),
            is_competitor: true,
            is_ai: false,
            incidents: 0,
        }
    }
}

/// `Matthew Hayward` → `M. Hayward`, `Bram van Gerwen` → `B. van Gerwen`;
/// single names stay as they are.
pub fn short_name(full: &str) -> String {
    let parts: Vec<&str> = full.split_whitespace().collect();
    match parts.as_slice() {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first, rest @ ..] => {
            let initial = first.chars().next().map(String::from).unwrap_or_default();
            format!("{initial}. {}", rest.join(" "))
        }
    }
}

/// Car shift-light points from the session YAML.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct ShiftPoints {
    pub first: f32,
    pub shift: f32,
    pub last: f32,
    pub blink: f32,
    pub redline: f32,
}

impl ShiftPoints {
    pub fn is_known(&self) -> bool {
        self.shift > 0.0 && self.last > self.first
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum ShiftState {
    #[default]
    Off,
    /// Lights filling between first and shift RPM.
    Building,
    /// At or past the shift point.
    Shift,
    /// At or past the blink RPM: lights flash.
    Blink,
}

/// The player's car, read straight from telemetry (never smoothed).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct CarState {
    /// m/s
    pub speed: f32,
    pub rpm: f32,
    pub gear: i32,
    pub throttle: f32,
    pub brake: f32,
    pub clutch: Option<f32>,
    /// Radians, positive left.
    pub steering: f32,
    pub steering_max: Option<f32>,
    pub abs_active: bool,
    pub oil_temp: Option<f32>,
    pub water_temp: Option<f32>,
    pub engine_warnings: u32,
    pub pit_limiter: bool,
    pub brake_bias: Option<f32>,
    pub abs: Option<f32>,
    pub traction_control: Option<f32>,
    pub traction_control2: Option<f32>,
    pub shift_points: ShiftPoints,
    pub shift_state: ShiftState,
    /// 0..1 fill of the shift lights (first → last RPM), or of the RPM bar
    /// against the redline when the car publishes no shift points.
    pub shift_fraction: f32,
}

/// One input-trace sample.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct InputSample {
    pub session_time: f64,
    pub throttle: f32,
    pub brake: f32,
    pub clutch: f32,
    /// −1 (full right) .. 1 (full left), normalised by the wheel lock.
    pub steering: f32,
    pub abs_active: bool,
}

/// The last [`INPUT_HISTORY_S`] seconds of inputs at the sim rate, oldest
/// first, so the input trace never has gaps even when its view skips frames.
pub const INPUT_HISTORY_S: f64 = 15.0;

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct InputHistory {
    pub samples: Vec<InputSample>,
}

/// Delta references for the lap timer (W1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize)]
pub enum DeltaReference {
    #[default]
    PersonalBest,
    SessionBest,
    LastLap,
    Optimal,
}

/// A live delta against one reference. `delta` freezes at its last valid
/// value while the SDK's `_OK` flag is false (W1 acceptance).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct DeltaInfo {
    pub delta: Option<f32>,
    /// True while the SDK reports the delta valid; false while frozen.
    pub is_live: bool,
    pub reference_time: Option<f32>,
    /// `reference_time + delta`.
    pub predicted: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct LapState {
    pub lap: i32,
    pub laps_completed: i32,
    pub current: f32,
    pub last: Option<f32>,
    pub best: Option<f32>,
    /// The player's best is the session best overall (shown purple).
    pub best_is_session_best: bool,
    pub session_best: Option<f32>,
    pub personal_best: DeltaInfo,
    pub session_best_delta: DeltaInfo,
    pub last_lap_delta: DeltaInfo,
    pub optimal_delta: DeltaInfo,
    pub stint_laps: i32,
    pub stint_time: f32,
    pub tyre_sets: Option<i32>,
    pub position: i32,
    pub class_position: i32,
}

impl LapState {
    pub fn delta(&self, reference: DeltaReference) -> &DeltaInfo {
        match reference {
            DeltaReference::PersonalBest => &self.personal_best,
            DeltaReference::SessionBest => &self.session_best_delta,
            DeltaReference::LastLap => &self.last_lap_delta,
            DeltaReference::Optimal => &self.optimal_delta,
        }
    }
}

/// One completed lap in the fuel history.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct FuelLap {
    pub lap: i32,
    /// Litres used.
    pub used: f32,
    pub time: f32,
    pub clean: bool,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct FuelState {
    /// Litres.
    pub level: Option<f32>,
    pub level_pct: Option<f32>,
    pub tank_capacity: Option<f32>,
    pub per_lap: Option<f32>,
    /// True while `per_lap` comes from `FuelUsePerHour`, before one clean lap.
    pub per_lap_is_estimate: bool,
    pub last_lap_used: Option<f32>,
    pub laps_left: Option<f32>,
    /// Seconds.
    pub time_left: Option<f32>,
    pub avg_lap_time: Option<f32>,
    /// Laps (fractional distance) the player still has to drive.
    pub laps_to_finish: Option<f32>,
    pub fuel_to_finish: Option<f32>,
    pub fuel_to_add: Option<f32>,
    /// First and last lap number on which one stop still reaches the finish.
    pub pit_window: Option<(i32, i32)>,
    pub clean_laps: usize,
    pub history: Arc<[FuelLap]>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FastestLap {
    pub car_ix: usize,
    #[serde(skip)]
    pub driver: Option<Arc<DriverCard>>,
    pub time: f32,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct SessionSummary {
    pub session_type: SessionType,
    pub session_name: String,
    pub track_name: String,
    pub elapsed: f64,
    pub remaining: Option<f64>,
    pub laps_remaining: Option<i32>,
    pub total_laps: Option<i32>,
    pub time_of_day: Option<f32>,
    pub incidents: Option<i32>,
    pub fastest_lap: Option<FastestLap>,
    pub air_temp: Option<f32>,
    pub track_temp: Option<f32>,
    pub player_class: String,
    pub car_count: usize,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct StandingRow {
    pub car_ix: usize,
    #[serde(skip)]
    pub driver: Arc<DriverCard>,
    /// Official position (`CarIdxPosition`, or by best lap outside races).
    pub position: i32,
    pub class_position: i32,
    /// Position by laps completed + lap distance.
    pub live_position: i32,
    pub live_class_position: i32,
    pub laps_completed: i32,
    /// Full laps behind the class leader (0 when on the lead lap).
    pub laps_down: i32,
    /// Seconds behind the class leader (race) or the class fastest lap.
    pub gap: Option<f32>,
    /// Seconds behind the car ahead in the class.
    pub interval: Option<f32>,
    pub last_lap: Option<f32>,
    pub best_lap: Option<f32>,
    pub on_pit_road: bool,
    pub in_pit_stall: bool,
    pub out_lap: bool,
    /// Not in the world: shown greyed, never removed (W3 acceptance).
    pub disconnected: bool,
    pub is_player: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ClassInfo {
    pub id: i32,
    pub name: String,
    pub colour: u32,
    pub car_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Standings {
    /// One row per competitor, in official order.
    pub rows: Vec<StandingRow>,
    /// Indices into `rows` in live (track) order.
    pub live_order: Vec<usize>,
    pub classes: Vec<ClassInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct RadarState {
    /// Cars alongside on the left (0, 1 or 2).
    pub left: u8,
    pub right: u8,
    /// True while the player is in the pit lane (bars never show there).
    pub suppressed: bool,
    /// Signed distance in metres to the nearest car by lap distance
    /// (positive ahead), within 15 m, for the distance fill.
    pub nearest_m: Option<f32>,
    /// Session time when the left side last had a car; `None` after the pit
    /// lane or a reset. Lets the widget hold a bar for its sticky time.
    pub left_seen: Option<f64>,
    pub right_seen: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct FlagState {
    pub primary: Flag,
    pub active: Vec<Flag>,
    pub raw: u32,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct PitState {
    pub speed_limit_kph: Option<f32>,
    pub speed_kph: f32,
    pub limiter_on: bool,
    pub on_pit_road: bool,
    pub over_limit: bool,
    /// Metres along the track to the player's pit box (positive ahead).
    pub distance_to_box_m: Option<f32>,
    pub cars_in_pit_lane_ahead: u32,
    pub service_status: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum Wetness {
    #[default]
    Unknown,
    Dry,
    MostlyDry,
    VeryLightlyWet,
    LightlyWet,
    ModeratelyWet,
    VeryWet,
    ExtremelyWet,
}

impl Wetness {
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::Dry,
            2 => Self::MostlyDry,
            3 => Self::VeryLightlyWet,
            4 => Self::LightlyWet,
            5 => Self::ModeratelyWet,
            6 => Self::VeryWet,
            7 => Self::ExtremelyWet,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "--",
            Self::Dry => "Dry",
            Self::MostlyDry => "Mostly dry",
            Self::VeryLightlyWet => "Damp",
            Self::LightlyWet => "Lightly wet",
            Self::ModeratelyWet => "Wet",
            Self::VeryWet => "Very wet",
            Self::ExtremelyWet => "Flooded",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct WeatherState {
    pub air_temp: Option<f32>,
    pub track_temp: Option<f32>,
    /// 0..1
    pub humidity: Option<f32>,
    /// 0..1
    pub precipitation: Option<f32>,
    pub wetness: Wetness,
    /// m/s
    pub wind_speed: Option<f32>,
    /// Radians, direction the wind blows from, relative to north.
    pub wind_dir: Option<f32>,
    /// Radians, relative to the car heading (0 = headwind).
    pub wind_relative: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MapCar {
    pub car_ix: usize,
    pub lap_dist_pct: f32,
    pub position: i32,
    pub car_number: String,
    pub class_id: i32,
    pub class_colour: u32,
    pub is_player: bool,
    pub on_pit_road: bool,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct TrackMapState {
    pub track_id: i32,
    #[serde(skip)]
    pub path: Option<Arc<TrackPath>>,
    pub cars: Vec<MapCar>,
    /// Lap fraction recorded so far while the first clean lap is captured.
    pub recording: Option<f32>,
    pub pit_box_pct: Option<f32>,
}

/// Visibility inputs for PLAT-02.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct SimState {
    pub is_on_track: bool,
    pub is_in_garage: bool,
    pub is_spectating: bool,
}

/// The derived race state for one frame.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct RaceSnapshot {
    pub seq: u64,
    pub connection: Connection,
    pub session_time: f64,
    pub sim: SimState,
    pub car: CarState,
    pub inputs: Arc<InputHistory>,
    pub lap: LapState,
    pub fuel: FuelState,
    pub session: SessionSummary,
    pub relative: Vec<RelativeRow>,
    pub standings: Standings,
    pub radar: RadarState,
    pub flags: FlagState,
    pub pit: PitState,
    pub weather: WeatherState,
    pub track_map: TrackMapState,
    #[serde(skip)]
    pub vars: VarTable,
    #[serde(skip)]
    pub session_info: Option<Arc<SessionInfo>>,
    #[serde(skip)]
    pub session_yaml: Option<Arc<str>>,
    /// Lap crossings so far; consumers that refresh "on every lap crossing"
    /// (Standings, fuel) compare it.
    pub lap_crossings: u64,
    /// Bumped whenever the driver list changes.
    pub roster_revision: u64,
    /// Seconds since local midnight on this PC, for the standings clock
    /// (W3). Stamped by the telemetry service; the model never reads the
    /// wall clock, so it is `None` in tests and not part of golden snapshots.
    #[serde(skip)]
    pub local_clock: Option<u32>,
}

/// Names of the derived metrics a DDU tile can bind to, with a short
/// description for the composer's picker.
pub const DERIVED_METRICS: &[(&str, &str)] = &[
    ("fuel_per_lap", "Average fuel per clean lap (L)"),
    ("laps_of_fuel", "Laps the fuel in the tank lasts"),
    ("time_of_fuel", "Time the fuel in the tank lasts (s)"),
    ("fuel_to_add", "Fuel to add at the next stop (L)"),
    ("fuel_to_finish", "Fuel needed to finish (L)"),
    ("laps_to_finish", "Laps left to drive"),
    ("last_lap_fuel", "Fuel used on the last lap (L)"),
    ("predicted_lap", "Predicted lap time (s)"),
    ("delta_best", "Live delta to personal best (s)"),
    ("delta_session_best", "Live delta to session best (s)"),
    ("delta_last", "Live delta to last lap (s)"),
    ("best_lap", "Personal best lap (s)"),
    ("last_lap", "Last lap (s)"),
    ("session_best", "Session best lap (s)"),
    ("stint_time", "Time in the current stint (s)"),
    ("stint_laps", "Laps in the current stint"),
    ("position", "Overall position"),
    ("class_position", "Class position"),
    ("gap_ahead", "Gap to the car ahead on track (s)"),
    ("gap_behind", "Gap to the car behind on track (s)"),
    ("speed_kph", "Speed (km/h)"),
    ("speed_mph", "Speed (mph)"),
    ("shift_fraction", "Shift light fill (0-1)"),
    ("incidents", "Incident count"),
];

impl RaceSnapshot {
    /// Value of a derived metric (see [`DERIVED_METRICS`]) or, failing that,
    /// a raw SDK variable. `None` when neither is available.
    pub fn metric(&self, name: &str) -> Option<f64> {
        let f = |v: Option<f32>| v.map(f64::from);
        let value = match name {
            "fuel_per_lap" => f(self.fuel.per_lap),
            "laps_of_fuel" => f(self.fuel.laps_left),
            "time_of_fuel" => f(self.fuel.time_left),
            "fuel_to_add" => f(self.fuel.fuel_to_add),
            "fuel_to_finish" => f(self.fuel.fuel_to_finish),
            "laps_to_finish" => f(self.fuel.laps_to_finish),
            "last_lap_fuel" => f(self.fuel.last_lap_used),
            "predicted_lap" => f(self.lap.personal_best.predicted),
            "delta_best" => f(self.lap.personal_best.delta),
            "delta_session_best" => f(self.lap.session_best_delta.delta),
            "delta_last" => f(self.lap.last_lap_delta.delta),
            "best_lap" => f(self.lap.best),
            "last_lap" => f(self.lap.last),
            "session_best" => f(self.lap.session_best),
            "stint_time" => Some(f64::from(self.lap.stint_time)),
            "stint_laps" => Some(f64::from(self.lap.stint_laps)),
            "position" => (self.lap.position > 0).then_some(f64::from(self.lap.position)),
            "class_position" => {
                (self.lap.class_position > 0).then_some(f64::from(self.lap.class_position))
            }
            "gap_ahead" => self.nearest_gap(true),
            "gap_behind" => self.nearest_gap(false),
            "speed_kph" => Some(f64::from(self.car.speed * 3.6)),
            "speed_mph" => Some(f64::from(self.car.speed * 2.236_936)),
            "shift_fraction" => Some(f64::from(self.car.shift_fraction)),
            "incidents" => self.session.incidents.map(f64::from),
            _ => return self.vars.value(name),
        };
        value.filter(|v| v.is_finite())
    }

    fn nearest_gap(&self, ahead: bool) -> Option<f64> {
        let player = self.relative.iter().position(|r| r.is_player)?;
        let row = if ahead {
            player.checked_sub(1).and_then(|ix| self.relative.get(ix))
        } else {
            self.relative.get(player + 1)
        }?;
        Some(f64::from(row.gap))
    }

    /// The player's own driver card.
    pub fn player_card(&self) -> Option<&Arc<DriverCard>> {
        self.standings
            .rows
            .iter()
            .find(|r| r.is_player)
            .map(|r| &r.driver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(short_name("Matthew Hayward"), "M. Hayward");
        assert_eq!(short_name("Bram van Gerwen"), "B. van Gerwen");
        assert_eq!(short_name("Solo"), "Solo");
        assert_eq!(short_name("  "), "");
    }

    #[test]
    fn metric_falls_back_to_raw_vars() {
        let snapshot = RaceSnapshot::default();
        assert_eq!(snapshot.metric("fuel_per_lap"), None);
        assert_eq!(snapshot.metric("dcBrakeBias"), None);
        assert_eq!(snapshot.metric("stint_laps"), Some(0.0));
    }
}
