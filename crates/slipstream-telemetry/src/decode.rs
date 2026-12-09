//! Shared frame decoding: one raw SDK telemetry row plus its variable layout
//! in, one [`TelemetryFrame`] out.
//!
//! Every adapter (live memory map, `.ibt` replay, kerb) ends in
//! [`FrameDecoder::decode`], so the mapping from SDK names to
//! [`PlayerFrame`] and [`FieldFrame`] fields lives in exactly one place.
//!
//! The decoder resolves every variable it needs to a byte offset once per
//! layout. Decoding a row is then a fixed sequence of bounds-checked
//! little-endian reads: no name lookups and no allocation beyond the output
//! vectors. A variable the source does not publish decodes to `None` (or the
//! field's documented default); a short or corrupt row never panics (NFR-12).

use std::collections::HashSet;
use std::sync::Arc;

use slipstream_model::input::{
    FieldFrame, PlayerFrame, TelemetryFrame, TrackSurface, VarCatalog, VarKind, VarMeta, VarTable,
};
use slipstream_model::session::{SessionInfo, SessionParseError};

use crate::source::SessionUpdate;

/// One variable of a row layout: its metadata and its byte offset in a row.
#[derive(Debug, Clone, PartialEq)]
pub struct VarLayout {
    pub meta: VarMeta,
    /// Byte offset of the first element within a telemetry row.
    pub offset: usize,
}

impl VarLayout {
    pub fn new(meta: VarMeta, offset: usize) -> Self {
        Self { meta, offset }
    }

    /// Bytes this variable occupies in a row.
    pub fn byte_len(&self) -> usize {
        kind_size(self.meta.kind).saturating_mul(self.meta.count)
    }
}

/// Size in bytes of one element of an SDK variable type.
pub fn kind_size(kind: VarKind) -> usize {
    match kind {
        VarKind::Char | VarKind::Bool => 1,
        VarKind::Int | VarKind::Bitfield | VarKind::Float => 4,
        VarKind::Double => 8,
    }
}

/// A resolved variable: where to read it and how to interpret the bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Slot {
    offset: usize,
    kind: VarKind,
    count: usize,
}

impl Slot {
    fn at(self, ix: usize) -> Option<usize> {
        if ix >= self.count {
            return None;
        }
        self.offset
            .checked_add(ix.checked_mul(kind_size(self.kind))?)
    }

    fn f64_at(self, data: &[u8], ix: usize) -> Option<f64> {
        let at = self.at(ix)?;
        match self.kind {
            VarKind::Char => data.get(at).map(|b| f64::from(*b)),
            VarKind::Bool => data.get(at).map(|b| f64::from(u8::from(*b != 0))),
            VarKind::Int => bytes::<4>(data, at).map(|b| f64::from(i32::from_le_bytes(b))),
            VarKind::Bitfield => bytes::<4>(data, at).map(|b| f64::from(u32::from_le_bytes(b))),
            VarKind::Float => bytes::<4>(data, at).map(|b| f64::from(f32::from_le_bytes(b))),
            VarKind::Double => bytes::<8>(data, at).map(f64::from_le_bytes),
        }
    }

    fn f32_at(self, data: &[u8], ix: usize) -> Option<f32> {
        match self.kind {
            VarKind::Float => bytes::<4>(data, self.at(ix)?).map(f32::from_le_bytes),
            _ => self.f64_at(data, ix).map(|v| v as f32),
        }
    }

    fn i32_at(self, data: &[u8], ix: usize) -> Option<i32> {
        match self.kind {
            VarKind::Int | VarKind::Bitfield => {
                bytes::<4>(data, self.at(ix)?).map(i32::from_le_bytes)
            }
            VarKind::Char | VarKind::Bool => data.get(self.at(ix)?).map(|b| i32::from(*b)),
            // `as` saturates; a NaN float becomes "not readable".
            VarKind::Float | VarKind::Double => self
                .f64_at(data, ix)
                .filter(|v| v.is_finite())
                .map(|v| v as i32),
        }
    }

    fn u32_at(self, data: &[u8], ix: usize) -> Option<u32> {
        match self.kind {
            VarKind::Int | VarKind::Bitfield => {
                bytes::<4>(data, self.at(ix)?).map(u32::from_le_bytes)
            }
            _ => self.i32_at(data, ix).map(|v| v as u32),
        }
    }

    fn bool_at(self, data: &[u8], ix: usize) -> Option<bool> {
        match self.kind {
            VarKind::Bool | VarKind::Char => data.get(self.at(ix)?).map(|b| *b != 0),
            VarKind::Int | VarKind::Bitfield => self.u32_at(data, ix).map(|v| v != 0),
            VarKind::Float | VarKind::Double => self.f64_at(data, ix).map(|v| v != 0.0),
        }
    }
}

fn bytes<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

// Field readers used by the player table below. Plain fields fall back to
// zero/false when the variable is missing; `opt_*` fields become `None` when
// the variable is missing or its value is not finite.

fn val_f64(data: &[u8], slot: Option<Slot>) -> f64 {
    slot.and_then(|s| s.f64_at(data, 0)).unwrap_or(0.0)
}

fn val_f32(data: &[u8], slot: Option<Slot>) -> f32 {
    slot.and_then(|s| s.f32_at(data, 0)).unwrap_or(0.0)
}

fn val_i32(data: &[u8], slot: Option<Slot>) -> i32 {
    slot.and_then(|s| s.i32_at(data, 0)).unwrap_or(0)
}

fn val_u32(data: &[u8], slot: Option<Slot>) -> u32 {
    slot.and_then(|s| s.u32_at(data, 0)).unwrap_or(0)
}

fn val_bool(data: &[u8], slot: Option<Slot>) -> bool {
    slot.and_then(|s| s.bool_at(data, 0)).unwrap_or(false)
}

fn opt_f64(data: &[u8], slot: Option<Slot>) -> Option<f64> {
    slot.and_then(|s| s.f64_at(data, 0))
        .filter(|v| v.is_finite())
}

fn opt_f32(data: &[u8], slot: Option<Slot>) -> Option<f32> {
    slot.and_then(|s| s.f32_at(data, 0))
        .filter(|v| v.is_finite())
}

fn opt_i32(data: &[u8], slot: Option<Slot>) -> Option<i32> {
    slot.and_then(|s| s.i32_at(data, 0))
}

/// Declares the `PlayerFrame` field ← SDK variable table once, and generates
/// the slot struct, its resolution and the per-row read from it. Alternative
/// SDK names are tried in order (older sim builds, deprecated names).
macro_rules! player_vars {
    ($( $field:ident : $read:ident <- $($sdk:literal)|+ ;)*) => {
        #[derive(Debug, Clone, Default)]
        struct PlayerSlots {
            $( $field: Option<Slot>, )*
        }

        impl PlayerSlots {
            fn resolve(find: &dyn Fn(&str) -> Option<Slot>) -> Self {
                Self {
                    $( $field: None $( .or_else(|| find($sdk)) )+, )*
                }
            }

            fn read(&self, data: &[u8], out: &mut PlayerFrame) {
                $( out.$field = $read(data, self.$field); )*
            }
        }

        /// Every SDK variable name the decoder reads into [`PlayerFrame`]
        /// (alternatives included), in declaration order.
        pub const PLAYER_VARS: &[&str] = &[$( $( $sdk ),+ ),*];
    };
}

player_vars! {
    // Session
    session_time: val_f64 <- "SessionTime";
    session_tick: val_i32 <- "SessionTick";
    session_num: val_i32 <- "SessionNum";
    session_unique_id: val_i32 <- "SessionUniqueID";
    session_time_remain: opt_f64 <- "SessionTimeRemain";
    session_laps_remain: opt_i32 <- "SessionLapsRemainEx" | "SessionLapsRemain";
    session_state: val_i32 <- "SessionState";
    session_flags: val_u32 <- "SessionFlags";
    session_time_of_day: opt_f32 <- "SessionTimeOfDay";

    // Player state
    is_on_track: val_bool <- "IsOnTrack";
    is_on_track_car: val_bool <- "IsOnTrackCar";
    is_in_garage: val_bool <- "IsInGarage";
    is_replay_playing: val_bool <- "IsReplayPlaying";
    on_pit_road: val_bool <- "OnPitRoad";
    incidents: opt_i32 <- "PlayerCarMyIncidentCount";
    pit_sv_status: opt_i32 <- "PlayerCarPitSvStatus";
    car_left_right: val_i32 <- "CarLeftRight";
    tire_sets_used: opt_i32 <- "TireSetsUsed";

    // Driver inputs
    throttle: val_f32 <- "Throttle";
    brake: val_f32 <- "Brake";
    clutch: opt_f32 <- "Clutch";
    steering: val_f32 <- "SteeringWheelAngle";
    steering_max: opt_f32 <- "SteeringWheelAngleMax";
    abs_active: val_bool <- "BrakeABSactive";

    // Engine and car
    speed: val_f32 <- "Speed";
    rpm: val_f32 <- "RPM";
    gear: val_i32 <- "Gear";
    oil_temp: opt_f32 <- "OilTemp";
    water_temp: opt_f32 <- "WaterTemp";
    engine_warnings: val_u32 <- "EngineWarnings";

    // In-car controls
    dc_brake_bias: opt_f32 <- "dcBrakeBias";
    dc_abs: opt_f32 <- "dcABS";
    dc_traction_control: opt_f32 <- "dcTractionControl";
    dc_traction_control2: opt_f32 <- "dcTractionControl2";

    // Lap timing
    lap: val_i32 <- "Lap";
    lap_completed: val_i32 <- "LapCompleted";
    lap_dist_pct: val_f32 <- "LapDistPct";
    lap_current_lap_time: val_f32 <- "LapCurrentLapTime";
    lap_last_lap_time: opt_f32 <- "LapLastLapTime";
    lap_best_lap_time: opt_f32 <- "LapBestLapTime";
    lap_delta_to_best: opt_f32 <- "LapDeltaToBestLap";
    lap_delta_to_best_ok: val_bool <- "LapDeltaToBestLap_OK";
    lap_delta_to_session_best: opt_f32 <- "LapDeltaToSessionBestLap";
    lap_delta_to_session_best_ok: val_bool <- "LapDeltaToSessionBestLap_OK";
    lap_delta_to_optimal: opt_f32 <- "LapDeltaToOptimalLap";
    lap_delta_to_optimal_ok: val_bool <- "LapDeltaToOptimalLap_OK";
    // The SDK spells this one "Lastl".
    lap_delta_to_last: opt_f32 <- "LapDeltaToSessionLastlLap" | "LapDeltaToSessionLastLap";
    lap_delta_to_last_ok: val_bool <- "LapDeltaToSessionLastlLap_OK" | "LapDeltaToSessionLastLap_OK";

    // Fuel
    fuel_level: opt_f32 <- "FuelLevel";
    fuel_level_pct: opt_f32 <- "FuelLevelPct";
    fuel_use_per_hour: opt_f32 <- "FuelUsePerHour";

    // Environment
    air_temp: opt_f32 <- "AirTemp";
    track_temp: opt_f32 <- "TrackTempCrew" | "TrackTemp";
    relative_humidity: opt_f32 <- "RelativeHumidity";
    precipitation: opt_f32 <- "Precipitation";
    track_wetness: opt_i32 <- "TrackWetness";
    wind_vel: opt_f32 <- "WindVel";
    wind_dir: opt_f32 <- "WindDir";
    yaw_north: opt_f32 <- "YawNorth";

    // Motion
    velocity_x: opt_f32 <- "VelocityX";
    velocity_y: opt_f32 <- "VelocityY";
    yaw: opt_f32 <- "Yaw";
}

/// SDK names of the 64-slot field arrays the decoder reads into [`FieldFrame`].
pub const FIELD_VARS: &[&str] = &[
    "CarIdxLap",
    "CarIdxLapCompleted",
    "CarIdxLapDistPct",
    "CarIdxPosition",
    "CarIdxClassPosition",
    "CarIdxEstTime",
    "CarIdxF2Time",
    "CarIdxLastLapTime",
    "CarIdxBestLapTime",
    "CarIdxOnPitRoad",
    "CarIdxTrackSurface",
];

#[derive(Debug, Clone, Default)]
struct FieldSlots {
    lap: Option<Slot>,
    lap_completed: Option<Slot>,
    lap_dist_pct: Option<Slot>,
    position: Option<Slot>,
    class_position: Option<Slot>,
    est_time: Option<Slot>,
    f2_time: Option<Slot>,
    last_lap_time: Option<Slot>,
    best_lap_time: Option<Slot>,
    on_pit_road: Option<Slot>,
    track_surface: Option<Slot>,
}

impl FieldSlots {
    fn resolve(find: &dyn Fn(&str) -> Option<Slot>) -> Self {
        Self {
            lap: find("CarIdxLap"),
            lap_completed: find("CarIdxLapCompleted"),
            lap_dist_pct: find("CarIdxLapDistPct"),
            position: find("CarIdxPosition"),
            class_position: find("CarIdxClassPosition"),
            est_time: find("CarIdxEstTime"),
            f2_time: find("CarIdxF2Time"),
            last_lap_time: find("CarIdxLastLapTime"),
            best_lap_time: find("CarIdxBestLapTime"),
            on_pit_road: find("CarIdxOnPitRoad"),
            track_surface: find("CarIdxTrackSurface"),
        }
    }

    fn read(&self, data: &[u8]) -> FieldFrame {
        let mut field = FieldFrame::default();
        fill(data, self.lap, &mut field.lap, Slot::i32_at);
        fill(
            data,
            self.lap_completed,
            &mut field.lap_completed,
            Slot::i32_at,
        );
        fill(
            data,
            self.lap_dist_pct,
            &mut field.lap_dist_pct,
            Slot::f32_at,
        );
        fill(data, self.position, &mut field.position, Slot::i32_at);
        fill(
            data,
            self.class_position,
            &mut field.class_position,
            Slot::i32_at,
        );
        fill(data, self.est_time, &mut field.est_time, Slot::f32_at);
        fill(data, self.f2_time, &mut field.f2_time, Slot::f32_at);
        fill(
            data,
            self.last_lap_time,
            &mut field.last_lap_time,
            Slot::f32_at,
        );
        fill(
            data,
            self.best_lap_time,
            &mut field.best_lap_time,
            Slot::f32_at,
        );
        fill(
            data,
            self.on_pit_road,
            &mut field.on_pit_road,
            Slot::bool_at,
        );
        if let Some(slot) = self.track_surface {
            for (ix, out) in field.track_surface.iter_mut().enumerate() {
                if let Some(raw) = slot.i32_at(data, ix) {
                    *out = TrackSurface::from_raw(raw);
                }
            }
        }
        field
    }
}

/// Overwrites `out[ix]` with element `ix` of the array wherever it is
/// readable; slots past the array's length keep their defaults.
fn fill<T>(
    data: &[u8],
    slot: Option<Slot>,
    out: &mut [T],
    read: fn(Slot, &[u8], usize) -> Option<T>,
) {
    let Some(slot) = slot else { return };
    for (ix, value) in out.iter_mut().enumerate().take(slot.count) {
        if let Some(v) = read(slot, data, ix) {
            *value = v;
        }
    }
}

/// Decodes raw telemetry rows of one layout into [`TelemetryFrame`]s.
///
/// Build one per variable layout (per connection, per `.ibt` file) and
/// reuse it for every row: the catalog is shared by every frame's
/// [`VarTable`] and offsets are resolved only here.
#[derive(Debug, Clone)]
pub struct FrameDecoder {
    catalog: Arc<VarCatalog>,
    /// Aligned with `catalog`: where each variable's first element lives.
    scalars: Vec<Slot>,
    player: PlayerSlots,
    field: FieldSlots,
    row_len: usize,
}

impl FrameDecoder {
    /// Builds a decoder for rows of `row_len` bytes (0 = unknown, no
    /// check). Variables that do not fit in the row, have no elements or
    /// repeat an earlier name are dropped.
    pub fn new(mut layout: Vec<VarLayout>, row_len: usize) -> Self {
        layout.sort_by_key(|var| var.offset);
        let mut seen = HashSet::with_capacity(layout.len());
        layout.retain(|var| {
            let end = var.offset.checked_add(var.byte_len());
            let fits = row_len == 0 || end.is_some_and(|end| end <= row_len);
            var.meta.count > 0 && fits && seen.insert(var.meta.name.clone())
        });

        let scalars: Vec<Slot> = layout
            .iter()
            .map(|var| Slot {
                offset: var.offset,
                kind: var.meta.kind,
                count: var.meta.count,
            })
            .collect();
        let catalog = Arc::new(VarCatalog::new(
            layout.into_iter().map(|var| var.meta).collect(),
        ));
        let find = |name: &str| {
            catalog
                .index_of(name)
                .and_then(|ix| scalars.get(ix).copied())
        };
        let player = PlayerSlots::resolve(&find);
        let field = FieldSlots::resolve(&find);
        Self {
            catalog,
            scalars,
            player,
            field,
            row_len,
        }
    }

    /// Every variable of the layout, for the Telemetry Inspector (W15).
    pub fn catalog(&self) -> &Arc<VarCatalog> {
        &self.catalog
    }

    /// Row length this decoder was built for (0 = unknown).
    pub fn row_len(&self) -> usize {
        self.row_len
    }

    /// Decodes one row. A short row decodes what it can; the rest becomes
    /// `None`, defaults and `NaN` in the [`VarTable`].
    pub fn decode(&self, data: &[u8]) -> TelemetryFrame {
        let mut player = PlayerFrame::default();
        self.player.read(data, &mut player);
        let field = self.field.read(data);
        let values = self
            .scalars
            .iter()
            .map(|slot| slot.f64_at(data, 0).unwrap_or(f64::NAN))
            .collect();
        let vars = VarTable::new(Arc::clone(&self.catalog), values);
        TelemetryFrame::new(player, field, vars)
    }
}

/// Builds the layout from a pitwall schema. pitwall reports `.ibt` bitfields
/// as `Int32`; that only changes the [`VarKind`] label, not the bits read.
/// Only the live adapter (Windows) and the tests use it.
#[cfg(any(windows, test))]
pub(crate) fn layout_from_pitwall<'a>(
    vars: impl IntoIterator<Item = &'a pitwall::VariableInfo>,
) -> Vec<VarLayout> {
    use pitwall::VariableType as T;
    vars.into_iter()
        .filter_map(|info| {
            let kind = match info.data_type {
                T::Char | T::Int8 | T::UInt8 => VarKind::Char,
                T::Bool => VarKind::Bool,
                T::Int32 => VarKind::Int,
                T::UInt32 | T::BitField => VarKind::Bitfield,
                T::Float32 => VarKind::Float,
                T::Float64 => VarKind::Double,
                // Not irsdk types; never produced by an iRacing source.
                T::Int16 | T::UInt16 => return None,
            };
            let meta = VarMeta::new(info.name.clone(), info.units.clone(), kind)
                .with_description(info.description.clone())
                .with_count(info.count);
            Some(VarLayout::new(meta, info.offset))
        })
        .collect()
}

/// The marker the sim writes into `WeekendInfo` when `irsdkUTF8SessionStr=1`.
const UTF8_MARKER: &[u8] = b"Encoding: UTF8";

/// Decodes text the sim wrote: the session YAML and variable header strings.
///
/// The sim writes iso-8859-1 unless `irsdkUTF8SessionStr=1`, in which case
/// the YAML announces `Encoding: UTF8`. Text ends at the first NUL. Bytes
/// that are valid UTF-8 are taken as UTF-8 (pure ASCII is identical in both);
/// anything else is decoded as Windows-1252, the printable superset of
/// iso-8859-1. pitwall only accepts UTF-8, so a session with one accented
/// driver name would otherwise be lost.
pub fn decode_sim_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    let head = &bytes[..bytes.len().min(256)];
    if head.windows(UTF8_MARKER.len()).any(|w| w == UTF8_MARKER) {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|b| cp1252_char(*b)).collect(),
    }
}

fn cp1252_char(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}',
        '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Parses a session YAML revision into a [`SessionUpdate`].
///
/// A YAML that does not parse still produces an update (with an empty
/// [`SessionInfo`]) so the raw text reaches the Telemetry Inspector. The log
/// line carries only the error position, never YAML content, so driver names
/// cannot leak into logs (NFR-24).
pub fn session_update(raw: String, revision: i32) -> SessionUpdate {
    let info = match SessionInfo::from_yaml(&raw) {
        Ok(info) => info,
        Err(err) => {
            let location = match &err {
                SessionParseError::Yaml(yaml) => yaml.location(),
            };
            tracing::warn!(
                revision,
                line = location.as_ref().map(|l| l.line()),
                column = location.as_ref().map(|l| l.column()),
                "session YAML could not be parsed; continuing with an empty session"
            );
            SessionInfo::default()
        }
    };
    SessionUpdate {
        info: Arc::new(info),
        raw: Arc::from(raw),
        revision,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{IbtBuilder, sample_ibt};
    use slipstream_model::input::MAX_CARS;

    fn decoded_sample_frame(ix: usize) -> TelemetryFrame {
        let ibt = sample_ibt(ix + 1);
        let decoder = FrameDecoder::new(ibt.layout(), ibt.row_len());
        decoder.decode(&ibt.frames()[ix])
    }

    #[test]
    fn decodes_player_values() {
        let frame = decoded_sample_frame(30);
        let p = &frame.player;
        assert_eq!(p.session_time, 30.0 / 60.0);
        assert_eq!(p.session_tick, 30);
        assert_eq!(p.session_num, 0);
        assert_eq!(p.session_unique_id, 7);
        assert_eq!(p.session_laps_remain, Some(9));
        assert_eq!(p.session_time_remain, Some(1800.0 - 30.0 / 60.0));
        // Bit 31 survives the round trip through a signed SDK int.
        assert_eq!(p.session_flags, 0x8000_0004);
        assert!(p.is_on_track && p.is_on_track_car && !p.is_in_garage);
        assert_eq!(p.incidents, Some(2));
        assert_eq!(p.pit_sv_status, Some(0));
        assert_eq!(p.car_left_right, 1);
        assert_eq!(p.tire_sets_used, Some(1));
        assert_eq!(p.speed, 15.0);
        assert_eq!(p.rpm, 6000.0);
        assert_eq!(p.gear, 3);
        assert_eq!(p.throttle, 0.75);
        assert!(p.abs_active);
        assert_eq!(p.dc_brake_bias, Some(54.5));
        assert_eq!(p.lap, 2);
        assert_eq!(p.lap_completed, 1);
        assert_eq!(p.lap_delta_to_best, Some(-0.25));
        assert!(p.lap_delta_to_best_ok);
        assert_eq!(p.lap_delta_to_last, Some(0.5));
        assert!(p.lap_delta_to_last_ok);
        assert_eq!(p.fuel_level, Some(20.0));
        assert_eq!(p.track_temp, Some(31.5));
        assert_eq!(p.track_wetness, Some(1));
        assert_eq!(p.velocity_x, Some(15.0));
        assert_eq!(p.yaw, Some(0.5));
    }

    #[test]
    fn decodes_field_arrays() {
        let frame = decoded_sample_frame(10);
        let f = &frame.field;
        assert_eq!(f.lap.len(), MAX_CARS);
        assert_eq!(&f.position[..4], &[1, 2, 0, 0]);
        assert_eq!(&f.lap[..3], &[2, 2, 0]);
        assert!((f.lap_dist_pct[1] - (0.10 + 10.0 * 0.001)).abs() < 1e-6);
        assert!(f.on_pit_road[1] && !f.on_pit_road[0]);
        assert_eq!(f.track_surface[0], TrackSurface::OnTrack);
        assert_eq!(f.track_surface[2], TrackSurface::InPitStall);
        assert_eq!(f.track_surface[63], TrackSurface::NotInWorld);
        assert_eq!(f.est_time[1], 1.5);
        assert_eq!(f.best_lap_time[0], 92.5);
    }

    #[test]
    fn missing_vars_are_none_or_default() {
        let frame = decoded_sample_frame(0);
        // The sample car does not publish these.
        assert_eq!(frame.player.dc_traction_control2, None);
        assert_eq!(frame.player.clutch, None);
        assert_eq!(frame.player.wind_vel, None);
        assert!(!frame.vars.has("dcTractionControl2"));
        assert_eq!(frame.vars.value("dcTractionControl2"), None);
        // CarIdxF2Time is missing too: defaults stay.
        assert_eq!(frame.field.f2_time, vec![0.0; MAX_CARS]);
    }

    #[test]
    fn var_table_has_every_variable() {
        let ibt = sample_ibt(1);
        let decoder = FrameDecoder::new(ibt.layout(), ibt.row_len());
        let frame = decoder.decode(&ibt.frames()[0]);
        assert_eq!(frame.vars.catalog().len(), ibt.layout().len());
        assert_eq!(frame.vars.value("Gear"), Some(3.0));
        assert_eq!(
            frame.vars.value("SessionFlags"),
            Some(f64::from(0x8000_0004u32))
        );
        // Arrays contribute their first element.
        assert_eq!(frame.vars.value("CarIdxPosition"), Some(1.0));
        let meta = frame.vars.catalog().get(0).map(|m| m.name.clone());
        assert_eq!(meta.as_deref(), Some("SessionTime"));
    }

    #[test]
    fn short_or_empty_rows_never_panic() {
        let ibt = sample_ibt(1);
        let decoder = FrameDecoder::new(ibt.layout(), ibt.row_len());
        let row = &ibt.frames()[0];
        for len in [0, 1, 7, row.len() / 2, row.len() - 1] {
            let frame = decoder.decode(&row[..len]);
            assert_eq!(frame.field.lap.len(), MAX_CARS);
        }
        let empty = decoder.decode(&[]);
        assert_eq!(empty.player.fuel_level, None);
        assert!(empty.vars.values().iter().all(|v| v.is_nan()));
    }

    #[test]
    fn drops_vars_outside_the_row() {
        let layout = vec![
            VarLayout::new(VarMeta::new("Speed", "m/s", VarKind::Float), 0),
            VarLayout::new(VarMeta::new("RPM", "rpm", VarKind::Float), 8),
            VarLayout::new(VarMeta::new("Speed", "m/s", VarKind::Float), 4),
        ];
        let decoder = FrameDecoder::new(layout, 8);
        assert_eq!(decoder.catalog().len(), 1);
        let mut row = [0u8; 8];
        row[0..4].copy_from_slice(&12.5f32.to_le_bytes());
        assert_eq!(decoder.decode(&row).player.speed, 12.5);
        assert_eq!(decoder.decode(&row).player.rpm, 0.0);
    }

    #[test]
    fn short_field_arrays_keep_defaults() {
        let mut ibt = IbtBuilder::new(60).var("CarIdxPosition", VarKind::Int, 4, "");
        ibt.frame(|f| {
            f.set_i32_at("CarIdxPosition", 3, 9);
        });
        let decoder = FrameDecoder::new(ibt.layout(), ibt.row_len());
        let frame = decoder.decode(&ibt.frames()[0]);
        assert_eq!(frame.field.position[3], 9);
        assert_eq!(frame.field.position[4], 0);
    }

    #[test]
    fn pitwall_schema_gives_the_same_frames() {
        let ibt = sample_ibt(3);
        let reader = pitwall::IbtReader::from_bytes(&ibt.build()).expect("valid ibt");
        let schema = reader.variables();
        let from_pitwall = FrameDecoder::new(
            layout_from_pitwall(schema.variables.values()),
            schema.frame_size,
        );
        let ours = FrameDecoder::new(ibt.layout(), ibt.row_len());
        let row = &ibt.frames()[2];
        let a = from_pitwall.decode(row);
        let b = ours.decode(row);
        assert_eq!(a.player, b.player);
        assert_eq!(a.field, b.field);
        assert_eq!(a.vars.catalog().len(), b.vars.catalog().len());
    }

    #[test]
    fn decodes_latin1_and_utf8_text() {
        assert_eq!(decode_sim_text(b"Jos\xe9 P\xe9rez\0garbage"), "José Pérez");
        assert_eq!(
            decode_sim_text(b"a \x93quote\x94 \x80"),
            "a \u{201C}quote\u{201D} €"
        );
        assert_eq!(decode_sim_text("Zoë".as_bytes()), "Zoë");
        let utf8 = "---\nWeekendInfo:\n Encoding: UTF8\n UserName: Łukasz\n";
        assert_eq!(decode_sim_text(utf8.as_bytes()), utf8);
    }

    #[test]
    fn bad_yaml_still_yields_a_session_update() {
        let update = session_update("WeekendInfo: [unclosed".to_owned(), 4);
        assert_eq!(update.revision, 4);
        assert!(update.info.driver_info.drivers.is_empty());
        assert_eq!(&*update.raw, "WeekendInfo: [unclosed");
    }

    #[test]
    fn player_var_table_lists_appendix_names() {
        for name in [
            "LapDeltaToBestLap_OK",
            "dcBrakeBias",
            "PlayerCarMyIncidentCount",
            "PlayerCarPitSvStatus",
            "CarLeftRight",
            "TrackTempCrew",
            "SessionLapsRemainEx",
            "SessionUniqueID",
            "TireSetsUsed",
            "VelocityX",
            "Yaw",
        ] {
            assert!(PLAYER_VARS.contains(&name), "{name} is not decoded");
        }
    }
}
