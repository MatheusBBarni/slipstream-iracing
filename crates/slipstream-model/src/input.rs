//! Raw inputs to the derivation engine: one telemetry frame per SDK tick.
//!
//! A `TelemetrySource` adapter (in `slipstream-telemetry`) fills these types
//! from the live memory map, an `.ibt` file or the mock simulator. Every value
//! that a car may not publish is an `Option`, so widgets can render `--`
//! instead of a wrong value (NFR-12).

use std::collections::HashMap;
use std::sync::Arc;

/// Number of car slots in every `CarIdx*` array of the iRacing SDK.
pub const MAX_CARS: usize = 64;

/// `CarIdxTrackSurface` values (irsdk_TrkLoc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum TrackSurface {
    /// Car is not in the world: disconnected, in the garage or a spectator.
    #[default]
    NotInWorld,
    OffTrack,
    InPitStall,
    ApproachingPits,
    OnTrack,
}

impl TrackSurface {
    /// Maps the raw SDK integer; unknown values are treated as not in world.
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            0 => Self::OffTrack,
            1 => Self::InPitStall,
            2 => Self::ApproachingPits,
            3 => Self::OnTrack,
            _ => Self::NotInWorld,
        }
    }

    pub fn is_in_world(self) -> bool {
        self != Self::NotInWorld
    }
}

/// Telemetry of the player's own car, sampled at the sim rate (60 Hz).
///
/// Values the SDK always publishes are plain; values that depend on the car
/// or on the sim state are `Option`.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct PlayerFrame {
    // Session
    pub session_time: f64,
    pub session_tick: i32,
    pub session_num: i32,
    pub session_unique_id: i32,
    pub session_time_remain: Option<f64>,
    pub session_laps_remain: Option<i32>,
    pub session_state: i32,
    pub session_flags: u32,
    pub session_time_of_day: Option<f32>,
    pub session_info_update: i32,

    // Player state
    pub is_on_track: bool,
    pub is_on_track_car: bool,
    pub is_in_garage: bool,
    pub is_replay_playing: bool,
    pub on_pit_road: bool,
    pub incidents: Option<i32>,
    pub pit_sv_status: Option<i32>,
    pub car_left_right: i32,
    pub tire_sets_used: Option<i32>,

    // Driver inputs (0..1)
    pub throttle: f32,
    pub brake: f32,
    pub clutch: Option<f32>,
    pub steering: f32,
    pub steering_max: Option<f32>,
    pub abs_active: bool,

    // Engine and car
    /// m/s
    pub speed: f32,
    pub rpm: f32,
    /// -1 reverse, 0 neutral, 1.. forward
    pub gear: i32,
    pub oil_temp: Option<f32>,
    pub water_temp: Option<f32>,
    pub engine_warnings: u32,

    // In-car controls
    pub dc_brake_bias: Option<f32>,
    pub dc_abs: Option<f32>,
    pub dc_traction_control: Option<f32>,
    pub dc_traction_control2: Option<f32>,

    // Lap timing
    pub lap: i32,
    pub lap_completed: i32,
    pub lap_dist_pct: f32,
    pub lap_current_lap_time: f32,
    pub lap_last_lap_time: Option<f32>,
    pub lap_best_lap_time: Option<f32>,
    pub lap_delta_to_best: Option<f32>,
    pub lap_delta_to_best_ok: bool,
    pub lap_delta_to_session_best: Option<f32>,
    pub lap_delta_to_session_best_ok: bool,
    pub lap_delta_to_optimal: Option<f32>,
    pub lap_delta_to_optimal_ok: bool,
    pub lap_delta_to_last: Option<f32>,
    pub lap_delta_to_last_ok: bool,

    // Fuel (litres; FuelUsePerHour is kg/h in the SDK)
    pub fuel_level: Option<f32>,
    pub fuel_level_pct: Option<f32>,
    pub fuel_use_per_hour: Option<f32>,

    // Environment
    pub air_temp: Option<f32>,
    pub track_temp: Option<f32>,
    pub relative_humidity: Option<f32>,
    pub precipitation: Option<f32>,
    pub track_wetness: Option<i32>,
    pub wind_vel: Option<f32>,
    pub wind_dir: Option<f32>,
    pub yaw_north: Option<f32>,

    // Motion, for recording track paths (W10)
    pub velocity_x: Option<f32>,
    pub velocity_y: Option<f32>,
    pub yaw: Option<f32>,
}

/// The 64-slot `CarIdx*` arrays.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct FieldFrame {
    pub lap: Vec<i32>,
    pub lap_completed: Vec<i32>,
    pub lap_dist_pct: Vec<f32>,
    pub position: Vec<i32>,
    pub class_position: Vec<i32>,
    pub est_time: Vec<f32>,
    pub f2_time: Vec<f32>,
    pub last_lap_time: Vec<f32>,
    pub best_lap_time: Vec<f32>,
    pub on_pit_road: Vec<bool>,
    pub track_surface: Vec<TrackSurface>,
}

impl Default for FieldFrame {
    fn default() -> Self {
        Self {
            lap: vec![-1; MAX_CARS],
            lap_completed: vec![-1; MAX_CARS],
            lap_dist_pct: vec![-1.0; MAX_CARS],
            position: vec![0; MAX_CARS],
            class_position: vec![0; MAX_CARS],
            est_time: vec![0.0; MAX_CARS],
            f2_time: vec![0.0; MAX_CARS],
            last_lap_time: vec![-1.0; MAX_CARS],
            best_lap_time: vec![-1.0; MAX_CARS],
            on_pit_road: vec![false; MAX_CARS],
            track_surface: vec![TrackSurface::NotInWorld; MAX_CARS],
        }
    }
}

impl FieldFrame {
    /// Keeps every array at exactly [`MAX_CARS`] slots so indexing by a
    /// valid car index can never go out of bounds.
    pub fn normalise(&mut self) {
        self.lap.resize(MAX_CARS, -1);
        self.lap_completed.resize(MAX_CARS, -1);
        self.lap_dist_pct.resize(MAX_CARS, -1.0);
        self.position.resize(MAX_CARS, 0);
        self.class_position.resize(MAX_CARS, 0);
        self.est_time.resize(MAX_CARS, 0.0);
        self.f2_time.resize(MAX_CARS, 0.0);
        self.last_lap_time.resize(MAX_CARS, -1.0);
        self.best_lap_time.resize(MAX_CARS, -1.0);
        self.on_pit_road.resize(MAX_CARS, false);
        self.track_surface
            .resize(MAX_CARS, TrackSurface::NotInWorld);
    }
}

/// Metadata of one SDK variable, for the Telemetry Inspector (W15) and DDU
/// raw bindings.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct VarMeta {
    pub name: String,
    pub unit: String,
    pub description: String,
    pub kind: VarKind,
    /// Array length; 1 for scalars.
    pub count: usize,
}

impl VarMeta {
    pub fn new(name: impl Into<String>, unit: impl Into<String>, kind: VarKind) -> Self {
        Self {
            name: name.into(),
            unit: unit.into(),
            description: String::new(),
            kind,
            count: 1,
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarKind {
    Bool,
    Int,
    Bitfield,
    Float,
    Double,
    Char,
}

impl VarKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Bitfield => "bitfield",
            Self::Float => "float",
            Self::Double => "double",
            Self::Char => "char",
        }
    }
}

/// The set of variables a source publishes. Shared, immutable, rebuilt only
/// when the source (or the car) changes.
#[derive(Debug, Default)]
pub struct VarCatalog {
    vars: Vec<VarMeta>,
    by_name: HashMap<String, usize>,
}

impl VarCatalog {
    pub fn new(vars: Vec<VarMeta>) -> Self {
        let by_name = vars
            .iter()
            .enumerate()
            .map(|(ix, meta)| (meta.name.clone(), ix))
            .collect();
        Self { vars, by_name }
    }

    pub fn len(&self) -> usize {
        self.vars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.vars.is_empty()
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    pub fn get(&self, ix: usize) -> Option<&VarMeta> {
        self.vars.get(ix)
    }

    pub fn iter(&self) -> impl Iterator<Item = &VarMeta> {
        self.vars.iter()
    }
}

/// Scalar values of every variable in a [`VarCatalog`] for one frame (array
/// variables contribute their first element; the field arrays are typed in
/// [`FieldFrame`]). `NaN` marks a value that could not be read.
#[derive(Debug, Clone, Default)]
pub struct VarTable {
    catalog: Arc<VarCatalog>,
    values: Vec<f64>,
}

impl VarTable {
    pub fn new(catalog: Arc<VarCatalog>, mut values: Vec<f64>) -> Self {
        values.resize(catalog.len(), f64::NAN);
        Self { catalog, values }
    }

    pub fn catalog(&self) -> &Arc<VarCatalog> {
        &self.catalog
    }

    /// Value of a variable by SDK name; `None` if the source does not
    /// publish it (or it could not be read this frame).
    pub fn value(&self, name: &str) -> Option<f64> {
        let ix = self.catalog.index_of(name)?;
        self.values.get(ix).copied().filter(|v| v.is_finite())
    }

    pub fn has(&self, name: &str) -> bool {
        self.catalog.index_of(name).is_some()
    }

    pub fn values(&self) -> &[f64] {
        &self.values
    }
}

/// One SDK tick: everything the derivation engine needs.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct TelemetryFrame {
    pub player: PlayerFrame,
    pub field: FieldFrame,
    pub vars: VarTable,
}

impl TelemetryFrame {
    pub fn new(player: PlayerFrame, mut field: FieldFrame, vars: VarTable) -> Self {
        field.normalise();
        Self {
            player,
            field,
            vars,
        }
    }
}
