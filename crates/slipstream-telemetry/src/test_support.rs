//! Test support: a synthetic `.ibt` writer and a sample session.
//!
//! No real `.ibt` file may be committed without running it through
//! `ibt-anonymise`, and CI has no iRacing, so tests build small files in
//! the exact layout the sim writes (see [`crate::ibt`]). Enabled for this
//! crate's own tests and, through the `test-support` feature, for other
//! crates' tests and benches (`ibt-anonymise`, the decode bench).
//!
//! The driver names in [`sample_session_yaml`] are invented.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use slipstream_model::input::{
    MAX_CARS, PlayerFrame, TelemetryFrame, TrackSurface, VarKind, VarMeta,
};

use crate::mock::MockSim;

use crate::decode::{VarLayout, kind_size};
use crate::ibt::{
    DISK_SUB_HEADER_LEN, DiskSubHeader, HEADER_LEN, IbtHeader, SDK_VERSION, VAR_HEADER_LEN,
    encode_var_header,
};

/// Builds a synthetic `.ibt` file: header, disk sub-header, variable
/// headers, session YAML and telemetry rows, in that order (the sim's
/// layout).
#[derive(Debug, Clone)]
pub struct IbtBuilder {
    tick_rate: i32,
    session_info_update: i32,
    yaml: Vec<u8>,
    vars: Vec<VarLayout>,
    row_len: usize,
    frames: Vec<Vec<u8>>,
}

impl IbtBuilder {
    pub fn new(tick_rate: i32) -> Self {
        Self {
            tick_rate,
            session_info_update: 1,
            yaml: Vec::new(),
            vars: Vec::new(),
            row_len: 0,
            frames: Vec::new(),
        }
    }

    /// Appends a variable to the row layout, aligned to its element size.
    pub fn var(mut self, name: &str, kind: VarKind, count: usize, unit: &str) -> Self {
        let align = kind_size(kind);
        let offset = self.row_len.div_ceil(align) * align;
        let meta = VarMeta::new(name, unit, kind)
            .with_description(format!("synthetic {name}"))
            .with_count(count);
        let layout = VarLayout::new(meta, offset);
        self.row_len = offset + layout.byte_len();
        self.vars.push(layout);
        for row in &mut self.frames {
            row.resize(self.row_len, 0);
        }
        self
    }

    /// Session YAML bytes, written as-is (any encoding).
    pub fn session_yaml(mut self, yaml: impl Into<Vec<u8>>) -> Self {
        self.yaml = yaml.into();
        self
    }

    pub fn session_info_update(mut self, revision: i32) -> Self {
        self.session_info_update = revision;
        self
    }

    /// Appends one zero-filled row and lets `fill` set its values.
    pub fn frame(&mut self, fill: impl FnOnce(&mut RowWriter<'_>)) -> &mut Self {
        let mut row = vec![0u8; self.row_len];
        fill(&mut RowWriter {
            row: &mut row,
            vars: &self.vars,
        });
        self.frames.push(row);
        self
    }

    pub fn layout(&self) -> Vec<VarLayout> {
        self.vars.clone()
    }

    pub fn row_len(&self) -> usize {
        self.row_len
    }

    pub fn frames(&self) -> &[Vec<u8>] {
        &self.frames
    }

    pub fn yaml(&self) -> &[u8] {
        &self.yaml
    }

    pub fn tick_rate(&self) -> i32 {
        self.tick_rate
    }

    /// Byte offset of the session YAML in [`Self::build`]'s output.
    pub fn session_info_offset(&self) -> usize {
        HEADER_LEN + DISK_SUB_HEADER_LEN + self.vars.len() * VAR_HEADER_LEN
    }

    /// The complete file.
    pub fn build(&self) -> Vec<u8> {
        let var_header_offset = HEADER_LEN + DISK_SUB_HEADER_LEN;
        let session_offset = self.session_info_offset();
        let rows_offset = session_offset + self.yaml.len();
        let mut header = IbtHeader {
            version: SDK_VERSION,
            status: 1,
            tick_rate: self.tick_rate,
            session_info_update: self.session_info_update,
            session_info_len: to_i32(self.yaml.len()),
            session_info_offset: to_i32(session_offset),
            num_vars: to_i32(self.vars.len()),
            var_header_offset: to_i32(var_header_offset),
            num_buf: 1,
            buf_len: to_i32(self.row_len),
            ..IbtHeader::default()
        };
        header.var_bufs[0].tick_count = to_i32(self.frames.len());
        header.var_bufs[0].buf_offset = to_i32(rows_offset);
        let disk = DiskSubHeader {
            start_date: 1_700_000_000,
            start_time: 0.0,
            end_time: self.frames.len() as f64 / f64::from(self.tick_rate.max(1)),
            lap_count: 0,
            record_count: to_i32(self.frames.len()),
        };

        let mut out = Vec::with_capacity(rows_offset + self.frames.len() * self.row_len);
        out.extend_from_slice(&header.to_bytes());
        out.extend_from_slice(&disk.to_bytes());
        for var in &self.vars {
            out.extend_from_slice(&encode_var_header(var));
        }
        out.extend_from_slice(&self.yaml);
        for row in &self.frames {
            out.extend_from_slice(row);
        }
        out
    }

    pub fn write_to(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.build())
    }
}

fn to_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// Sets values in one row by variable name. Unknown names and indices are
/// ignored, so a test can describe a car that does not publish a variable.
pub struct RowWriter<'a> {
    row: &'a mut [u8],
    vars: &'a [VarLayout],
}

impl RowWriter<'_> {
    fn put(&mut self, name: &str, ix: usize, bytes: &[u8]) -> &mut Self {
        let Some(var) = self.vars.iter().find(|v| v.meta.name == name) else {
            return self;
        };
        if ix >= var.meta.count {
            return self;
        }
        let at = var.offset + ix * kind_size(var.meta.kind);
        let len = bytes.len().min(kind_size(var.meta.kind));
        if let Some(dst) = self.row.get_mut(at..at + len) {
            dst.copy_from_slice(&bytes[..len]);
        }
        self
    }

    pub fn set_f64(&mut self, name: &str, value: f64) -> &mut Self {
        self.put(name, 0, &value.to_le_bytes())
    }

    pub fn set_f32(&mut self, name: &str, value: f32) -> &mut Self {
        self.set_f32_at(name, 0, value)
    }

    pub fn set_i32(&mut self, name: &str, value: i32) -> &mut Self {
        self.set_i32_at(name, 0, value)
    }

    pub fn set_u32(&mut self, name: &str, value: u32) -> &mut Self {
        self.put(name, 0, &value.to_le_bytes())
    }

    pub fn set_bool(&mut self, name: &str, value: bool) -> &mut Self {
        self.set_bool_at(name, 0, value)
    }

    pub fn set_f32_at(&mut self, name: &str, ix: usize, value: f32) -> &mut Self {
        self.put(name, ix, &value.to_le_bytes())
    }

    pub fn set_i32_at(&mut self, name: &str, ix: usize, value: i32) -> &mut Self {
        self.put(name, ix, &value.to_le_bytes())
    }

    pub fn set_bool_at(&mut self, name: &str, ix: usize, value: bool) -> &mut Self {
        self.put(name, ix, &[u8::from(value)])
    }
}

/// A session YAML in the sim's shape: two race cars and a pace car, with
/// invented names, IDs and a club, plus results.
pub fn sample_session_yaml() -> String {
    "---
WeekendInfo:
 TrackName: synthetic ring
 TrackID: 999
 TrackLength: 3.70 km
 TrackDisplayName: Synthetic Ring
 TrackConfigName: Full
 TrackPitSpeedLimit: 72.00 kph
 SeriesID: 0
 SessionID: 31415926
 SubSessionID: 27182818
 LeagueID: 0
 EventType: Race
 NumCarClasses: 1

SessionInfo:
 Sessions:
 - SessionNum: 0
   SessionLaps: 10
   SessionTime: 1800.0000 sec
   SessionType: Race
   SessionName: RACE
   ResultsPositions:
   - Position: 1
     ClassPosition: 0
     CarIdx: 0
     Lap: 1
     FastestTime: 92.5000
     LastTime: 93.1000
     LapsComplete: 1
     Incidents: 2
     ReasonOutId: 0
   - Position: 2
     ClassPosition: 1
     CarIdx: 1
     Lap: 1
     FastestTime: 93.0000
     LastTime: 94.0000
     LapsComplete: 1
     Incidents: 0
     ReasonOutId: 0
   ResultsFastestLap:
   - CarIdx: 0
     FastestLap: 1
     FastestTime: 92.5000

DriverInfo:
 DriverCarIdx: 0
 DriverUserID: 424242
 PaceCarIdx: 2
 DriverCarRedLine: 7000.000
 DriverCarFuelMaxLtr: 40.000
 DriverCarMaxFuelPct: 1.000
 DriverCarFuelKgPerLtr: 0.750
 DriverCarEstLapTime: 92.0000
 DriverSetupName: zelda_quickstep_v2.sto
 Drivers:
 - CarIdx: 0
   UserName: Zelda Quickstep
   AbbrevName: Quickstep, Z
   Initials: ZQ
   UserID: 424242
   TeamID: 0
   TeamName: Zelda Quickstep
   CarNumber: \"7\"
   CarPath: mx5 mx52016
   CarID: 67
   CarClassID: 74
   CarClassShortName: MX5
   CarClassEstLapTime: 92.0000
   CarIsPaceCar: 0
   CarIsAI: 0
   IRating: 2150
   LicLevel: 14
   LicString: B 3.20
   ClubName: Atlantis
   ClubID: 77
   IsSpectator: 0
   CurDriverIncidentCount: 2
 - CarIdx: 1
   UserName: Yorick O'Brambleworth
   AbbrevName: O'Brambleworth, Y
   Initials: YO
   UserID: 515151
   TeamID: 990
   TeamName: Brambleworth Racing
   CarNumber: \"12\"
   CarPath: mx5 mx52016
   CarID: 67
   CarClassID: 74
   CarClassShortName: MX5
   CarClassEstLapTime: 92.0000
   CarIsPaceCar: 0
   CarIsAI: 0
   IRating: 1800
   LicLevel: 10
   LicString: C 2.50
   ClubName: Atlantis
   ClubID: 77
   IsSpectator: 0
   CurDriverIncidentCount: 0
 - CarIdx: 2
   UserName: Pace Car
   AbbrevName: Car, P
   Initials: PC
   UserID: -1
   TeamID: 0
   TeamName: Pace Car
   CarNumber: \"0\"
   CarPath: safety pcporsche911cup
   CarIsPaceCar: 1
   CarIsAI: 0
   IsSpectator: 0
   ClubName: None
   ClubID: 0

...
"
    .to_owned()
}

/// Invented names used in [`sample_session_yaml`], for "no names left"
/// assertions.
pub const SAMPLE_PRIVATE_STRINGS: &[&str] = &[
    "Zelda",
    "Quickstep",
    "Yorick",
    "Brambleworth",
    "424242",
    "515151",
    "Atlantis",
    "31415926",
    "27182818",
    "zelda_quickstep",
];

/// The variables of [`sample_ibt`]: every SDK name the decoder reads,
/// except `Clutch`, `dcTractionControl2`, `WindVel`, `WindDir` and
/// `CarIdxF2Time`, so tests can check that missing variables decode to
/// `None` or defaults.
pub fn sample_builder() -> IbtBuilder {
    use VarKind::{Bitfield, Bool, Double, Float, Int};
    let scalars: &[(&str, VarKind, &str)] = &[
        ("SessionTime", Double, "s"),
        ("SessionTick", Int, ""),
        ("SessionNum", Int, ""),
        ("SessionUniqueID", Int, ""),
        ("SessionTimeRemain", Double, "s"),
        ("SessionLapsRemainEx", Int, ""),
        ("SessionState", Int, ""),
        ("SessionFlags", Bitfield, "irsdk_Flags"),
        ("SessionTimeOfDay", Float, "s"),
        ("IsOnTrack", Bool, ""),
        ("IsOnTrackCar", Bool, ""),
        ("IsInGarage", Bool, ""),
        ("IsReplayPlaying", Bool, ""),
        ("OnPitRoad", Bool, ""),
        ("PlayerCarMyIncidentCount", Int, ""),
        ("PlayerCarPitSvStatus", Int, ""),
        ("CarLeftRight", Int, ""),
        ("TireSetsUsed", Int, ""),
        ("Throttle", Float, "%"),
        ("Brake", Float, "%"),
        ("SteeringWheelAngle", Float, "rad"),
        ("SteeringWheelAngleMax", Float, "rad"),
        ("BrakeABSactive", Bool, ""),
        ("Speed", Float, "m/s"),
        ("RPM", Float, "revs/min"),
        ("Gear", Int, ""),
        ("OilTemp", Float, "C"),
        ("WaterTemp", Float, "C"),
        ("EngineWarnings", Bitfield, "irsdk_EngineWarnings"),
        ("dcBrakeBias", Float, ""),
        ("dcABS", Float, ""),
        ("dcTractionControl", Float, ""),
        ("Lap", Int, ""),
        ("LapCompleted", Int, ""),
        ("LapDistPct", Float, "%"),
        ("LapCurrentLapTime", Float, "s"),
        ("LapLastLapTime", Float, "s"),
        ("LapBestLapTime", Float, "s"),
        ("LapDeltaToBestLap", Float, "s"),
        ("LapDeltaToBestLap_OK", Bool, ""),
        ("LapDeltaToSessionBestLap", Float, "s"),
        ("LapDeltaToSessionBestLap_OK", Bool, ""),
        ("LapDeltaToOptimalLap", Float, "s"),
        ("LapDeltaToOptimalLap_OK", Bool, ""),
        ("LapDeltaToSessionLastlLap", Float, "s"),
        ("LapDeltaToSessionLastlLap_OK", Bool, ""),
        ("FuelLevel", Float, "l"),
        ("FuelLevelPct", Float, "%"),
        ("FuelUsePerHour", Float, "kg/h"),
        ("AirTemp", Float, "C"),
        ("TrackTempCrew", Float, "C"),
        ("RelativeHumidity", Float, "%"),
        ("Precipitation", Float, "%"),
        ("TrackWetness", Int, "irsdk_TrackWetness"),
        ("YawNorth", Float, "rad"),
        ("VelocityX", Float, "m/s"),
        ("VelocityY", Float, "m/s"),
        ("Yaw", Float, "rad"),
    ];
    let arrays: &[(&str, VarKind, &str)] = &[
        ("CarIdxLap", Int, ""),
        ("CarIdxLapCompleted", Int, ""),
        ("CarIdxLapDistPct", Float, "%"),
        ("CarIdxPosition", Int, ""),
        ("CarIdxClassPosition", Int, ""),
        ("CarIdxEstTime", Float, "s"),
        ("CarIdxLastLapTime", Float, "s"),
        ("CarIdxBestLapTime", Float, "s"),
        ("CarIdxOnPitRoad", Bool, ""),
        ("CarIdxTrackSurface", Int, "irsdk_TrkLoc"),
    ];
    let mut builder = IbtBuilder::new(60).session_yaml(sample_session_yaml());
    for (name, kind, unit) in scalars {
        builder = builder.var(name, *kind, 1, unit);
    }
    for (name, kind, unit) in arrays {
        builder = builder.var(name, *kind, MAX_CARS, unit);
    }
    builder
}

/// Fills row `k` of the sample session: a two-car race in progress.
/// `SessionTick` is `k`, `SessionTime` is `k / 60`, `Speed` is `k / 2`.
pub fn fill_sample_row(row: &mut RowWriter<'_>, k: usize) {
    let t = k as f64 / 60.0;
    let kf = k as f32;
    row.set_f64("SessionTime", t)
        .set_i32("SessionTick", i32::try_from(k).unwrap_or(i32::MAX))
        .set_i32("SessionNum", 0)
        .set_i32("SessionUniqueID", 7)
        .set_f64("SessionTimeRemain", 1800.0 - t)
        .set_i32("SessionLapsRemainEx", 9)
        .set_i32("SessionState", 4)
        .set_u32("SessionFlags", 0x8000_0004)
        .set_f32("SessionTimeOfDay", 50_400.0 + t as f32)
        .set_bool("IsOnTrack", true)
        .set_bool("IsOnTrackCar", true)
        .set_i32("PlayerCarMyIncidentCount", 2)
        .set_i32("PlayerCarPitSvStatus", 0)
        .set_i32("CarLeftRight", 1)
        .set_i32("TireSetsUsed", 1)
        .set_f32("Throttle", 0.75)
        .set_f32("SteeringWheelAngle", 0.1)
        .set_f32("SteeringWheelAngleMax", 7.85)
        .set_bool("BrakeABSactive", true)
        .set_f32("Speed", kf * 0.5)
        .set_f32("RPM", 6000.0)
        .set_i32("Gear", 3)
        .set_f32("OilTemp", 90.0)
        .set_f32("WaterTemp", 85.0)
        .set_f32("dcBrakeBias", 54.5)
        .set_f32("dcABS", 3.0)
        .set_f32("dcTractionControl", 4.0)
        .set_i32("Lap", 2)
        .set_i32("LapCompleted", 1)
        .set_f32("LapDistPct", (k % 600) as f32 / 600.0)
        .set_f32("LapCurrentLapTime", t as f32)
        .set_f32("LapLastLapTime", 93.1)
        .set_f32("LapBestLapTime", 92.5)
        .set_f32("LapDeltaToBestLap", -0.25)
        .set_bool("LapDeltaToBestLap_OK", true)
        .set_f32("LapDeltaToSessionBestLap", 0.1)
        .set_bool("LapDeltaToSessionBestLap_OK", true)
        .set_f32("LapDeltaToOptimalLap", 0.3)
        .set_f32("LapDeltaToSessionLastlLap", 0.5)
        .set_bool("LapDeltaToSessionLastlLap_OK", true)
        .set_f32("FuelLevel", 20.0)
        .set_f32("FuelLevelPct", 0.5)
        .set_f32("FuelUsePerHour", 30.0)
        .set_f32("AirTemp", 22.0)
        .set_f32("TrackTempCrew", 31.5)
        .set_f32("RelativeHumidity", 0.5)
        .set_i32("TrackWetness", 1)
        .set_f32("YawNorth", 1.0)
        .set_f32("VelocityX", kf * 0.5)
        .set_f32("Yaw", 0.5);

    // Field arrays: cars 0 and 1 race, car 2 (pace car) sits in its stall,
    // every other slot is empty.
    for car in 0..MAX_CARS {
        let (lap, completed, pct, pos, est, last, best, pit, surface) = match car {
            0 => (2, 1, kf * 0.001, 1, 1.0, 93.1, 92.5, false, 3),
            1 => (2, 1, 0.1 + kf * 0.001, 2, 1.5, 94.0, 93.0, true, 2),
            2 => (0, -1, 0.2, 0, 0.0, -1.0, -1.0, true, 1),
            _ => (-1, -1, -1.0, 0, 0.0, -1.0, -1.0, false, -1),
        };
        row.set_i32_at("CarIdxLap", car, lap)
            .set_i32_at("CarIdxLapCompleted", car, completed)
            .set_f32_at("CarIdxLapDistPct", car, pct)
            .set_i32_at("CarIdxPosition", car, pos)
            .set_i32_at("CarIdxClassPosition", car, pos)
            .set_f32_at("CarIdxEstTime", car, est)
            .set_f32_at("CarIdxLastLapTime", car, last)
            .set_f32_at("CarIdxBestLapTime", car, best)
            .set_bool_at("CarIdxOnPitRoad", car, pit)
            .set_i32_at("CarIdxTrackSurface", car, surface);
    }
}

/// The sample session with `frames` rows at 60 Hz.
pub fn sample_ibt(frames: usize) -> IbtBuilder {
    let mut builder = sample_builder();
    for k in 0..frames {
        builder.frame(|row| fill_sample_row(row, k));
    }
    builder
}

/// A file path in the system temp directory that is deleted on drop.
#[derive(Debug)]
pub struct TempFile {
    path: PathBuf,
}

impl TempFile {
    /// A fresh, unique path (the file is not created).
    pub fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!("slipstream-{tag}-{}-{n}-{nanos}.ibt", std::process::id());
        Self {
            path: std::env::temp_dir().join(name),
        }
    }

    /// Writes `bytes` to a fresh temp file.
    pub fn with_bytes(tag: &str, bytes: &[u8]) -> std::io::Result<Self> {
        let file = Self::new(tag);
        std::fs::write(&file.path, bytes)?;
        Ok(file)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Records the first `seconds` of the mock race (stopping early if the
/// session restarts) as an `.ibt` image in the sim's layout: every variable
/// the decoder reads, the 64-slot `CarIdx*` arrays and the mock's session
/// YAML. Returns the builder and the frames the mock produced, so a test can
/// replay the file and compare. All names in it are invented by the mock.
pub fn record_mock_race(seed: u64, seconds: f64) -> (IbtBuilder, Vec<TelemetryFrame>) {
    let mut sim = MockSim::new(seed);
    let yaml = sim.session().raw.to_string();
    let mut frames = Vec::new();
    while sim.session_time() < seconds {
        let (frame, restarted) = sim.step();
        if restarted.is_some() {
            break;
        }
        frames.push(frame);
    }
    let first = frames.first().map(|f| f.player.clone()).unwrap_or_default();
    let mut builder = mock_layout(IbtBuilder::new(60).session_yaml(yaml), &first);
    for frame in &frames {
        builder.frame(|row| write_mock_row(row, frame));
    }
    (builder, frames)
}

/// The decoder's variables, in its types. Optional integers are only
/// declared when the mock publishes them, as a car that lacks one would.
fn mock_layout(b: IbtBuilder, first: &PlayerFrame) -> IbtBuilder {
    use VarKind::{Bitfield, Bool, Double, Float, Int};
    let mut b = b
        .var("SessionTime", Double, 1, "s")
        .var("SessionTick", Int, 1, "")
        .var("SessionNum", Int, 1, "")
        .var("SessionUniqueID", Int, 1, "")
        .var("SessionTimeRemain", Double, 1, "s")
        .var("SessionState", Int, 1, "irsdk_SessionState")
        .var("SessionFlags", Bitfield, 1, "irsdk_Flags")
        .var("SessionTimeOfDay", Float, 1, "s")
        .var("IsOnTrack", Bool, 1, "")
        .var("IsOnTrackCar", Bool, 1, "")
        .var("IsInGarage", Bool, 1, "")
        .var("IsReplayPlaying", Bool, 1, "")
        .var("OnPitRoad", Bool, 1, "")
        .var("CarLeftRight", Int, 1, "irsdk_CarLeftRight")
        .var("Throttle", Float, 1, "%")
        .var("Brake", Float, 1, "%")
        .var("Clutch", Float, 1, "%")
        .var("SteeringWheelAngle", Float, 1, "rad")
        .var("SteeringWheelAngleMax", Float, 1, "rad")
        .var("BrakeABSactive", Bool, 1, "")
        .var("Speed", Float, 1, "m/s")
        .var("RPM", Float, 1, "revs/min")
        .var("Gear", Int, 1, "")
        .var("OilTemp", Float, 1, "C")
        .var("WaterTemp", Float, 1, "C")
        .var("EngineWarnings", Bitfield, 1, "irsdk_EngineWarnings")
        .var("dcBrakeBias", Float, 1, "")
        .var("dcABS", Float, 1, "")
        .var("dcTractionControl", Float, 1, "")
        .var("dcTractionControl2", Float, 1, "")
        .var("Lap", Int, 1, "")
        .var("LapCompleted", Int, 1, "")
        .var("LapDistPct", Float, 1, "%")
        .var("LapCurrentLapTime", Float, 1, "s")
        .var("LapLastLapTime", Float, 1, "s")
        .var("LapBestLapTime", Float, 1, "s")
        .var("LapDeltaToBestLap", Float, 1, "s")
        .var("LapDeltaToBestLap_OK", Bool, 1, "")
        .var("LapDeltaToSessionBestLap", Float, 1, "s")
        .var("LapDeltaToSessionBestLap_OK", Bool, 1, "")
        .var("LapDeltaToOptimalLap", Float, 1, "s")
        .var("LapDeltaToOptimalLap_OK", Bool, 1, "")
        .var("LapDeltaToSessionLastlLap", Float, 1, "s")
        .var("LapDeltaToSessionLastlLap_OK", Bool, 1, "")
        .var("FuelLevel", Float, 1, "l")
        .var("FuelLevelPct", Float, 1, "%")
        .var("FuelUsePerHour", Float, 1, "kg/h")
        .var("AirTemp", Float, 1, "C")
        .var("TrackTempCrew", Float, 1, "C")
        .var("RelativeHumidity", Float, 1, "%")
        .var("Precipitation", Float, 1, "%")
        .var("WindVel", Float, 1, "m/s")
        .var("WindDir", Float, 1, "rad")
        .var("YawNorth", Float, 1, "rad")
        .var("VelocityX", Float, 1, "m/s")
        .var("VelocityY", Float, 1, "m/s")
        .var("Yaw", Float, 1, "rad");
    let optional = [
        ("SessionLapsRemainEx", first.session_laps_remain),
        ("PlayerCarMyIncidentCount", first.incidents),
        ("PlayerCarPitSvStatus", first.pit_sv_status),
        ("TireSetsUsed", first.tire_sets_used),
        ("TrackWetness", first.track_wetness),
    ];
    for (name, value) in optional {
        if value.is_some() {
            b = b.var(name, Int, 1, "");
        }
    }
    b.var("CarIdxLap", Int, MAX_CARS, "")
        .var("CarIdxLapCompleted", Int, MAX_CARS, "")
        .var("CarIdxLapDistPct", Float, MAX_CARS, "%")
        .var("CarIdxPosition", Int, MAX_CARS, "")
        .var("CarIdxClassPosition", Int, MAX_CARS, "")
        .var("CarIdxEstTime", Float, MAX_CARS, "s")
        .var("CarIdxF2Time", Float, MAX_CARS, "s")
        .var("CarIdxLastLapTime", Float, MAX_CARS, "s")
        .var("CarIdxBestLapTime", Float, MAX_CARS, "s")
        .var("CarIdxOnPitRoad", Bool, MAX_CARS, "")
        .var("CarIdxTrackSurface", Int, MAX_CARS, "irsdk_TrkLoc")
}

fn write_mock_row(row: &mut RowWriter<'_>, frame: &TelemetryFrame) {
    let p = &frame.player;
    let nan = |v: Option<f32>| v.unwrap_or(f32::NAN);
    row.set_f64("SessionTime", p.session_time)
        .set_i32("SessionTick", p.session_tick)
        .set_i32("SessionNum", p.session_num)
        .set_i32("SessionUniqueID", p.session_unique_id)
        .set_f64(
            "SessionTimeRemain",
            p.session_time_remain.unwrap_or(f64::NAN),
        )
        .set_i32("SessionState", p.session_state)
        .set_u32("SessionFlags", p.session_flags)
        .set_f32("SessionTimeOfDay", nan(p.session_time_of_day))
        .set_bool("IsOnTrack", p.is_on_track)
        .set_bool("IsOnTrackCar", p.is_on_track_car)
        .set_bool("IsInGarage", p.is_in_garage)
        .set_bool("IsReplayPlaying", p.is_replay_playing)
        .set_bool("OnPitRoad", p.on_pit_road)
        .set_i32("CarLeftRight", p.car_left_right)
        .set_f32("Throttle", p.throttle)
        .set_f32("Brake", p.brake)
        .set_f32("Clutch", nan(p.clutch))
        .set_f32("SteeringWheelAngle", p.steering)
        .set_f32("SteeringWheelAngleMax", nan(p.steering_max))
        .set_bool("BrakeABSactive", p.abs_active)
        .set_f32("Speed", p.speed)
        .set_f32("RPM", p.rpm)
        .set_i32("Gear", p.gear)
        .set_f32("OilTemp", nan(p.oil_temp))
        .set_f32("WaterTemp", nan(p.water_temp))
        .set_u32("EngineWarnings", p.engine_warnings)
        .set_f32("dcBrakeBias", nan(p.dc_brake_bias))
        .set_f32("dcABS", nan(p.dc_abs))
        .set_f32("dcTractionControl", nan(p.dc_traction_control))
        .set_f32("dcTractionControl2", nan(p.dc_traction_control2))
        .set_i32("Lap", p.lap)
        .set_i32("LapCompleted", p.lap_completed)
        .set_f32("LapDistPct", p.lap_dist_pct)
        .set_f32("LapCurrentLapTime", p.lap_current_lap_time)
        .set_f32("LapLastLapTime", nan(p.lap_last_lap_time))
        .set_f32("LapBestLapTime", nan(p.lap_best_lap_time))
        .set_f32("LapDeltaToBestLap", nan(p.lap_delta_to_best))
        .set_bool("LapDeltaToBestLap_OK", p.lap_delta_to_best_ok)
        .set_f32("LapDeltaToSessionBestLap", nan(p.lap_delta_to_session_best))
        .set_bool(
            "LapDeltaToSessionBestLap_OK",
            p.lap_delta_to_session_best_ok,
        )
        .set_f32("LapDeltaToOptimalLap", nan(p.lap_delta_to_optimal))
        .set_bool("LapDeltaToOptimalLap_OK", p.lap_delta_to_optimal_ok)
        .set_f32("LapDeltaToSessionLastlLap", nan(p.lap_delta_to_last))
        .set_bool("LapDeltaToSessionLastlLap_OK", p.lap_delta_to_last_ok)
        .set_f32("FuelLevel", nan(p.fuel_level))
        .set_f32("FuelLevelPct", nan(p.fuel_level_pct))
        .set_f32("FuelUsePerHour", nan(p.fuel_use_per_hour))
        .set_f32("AirTemp", nan(p.air_temp))
        .set_f32("TrackTempCrew", nan(p.track_temp))
        .set_f32("RelativeHumidity", nan(p.relative_humidity))
        .set_f32("Precipitation", nan(p.precipitation))
        .set_f32("WindVel", nan(p.wind_vel))
        .set_f32("WindDir", nan(p.wind_dir))
        .set_f32("YawNorth", nan(p.yaw_north))
        .set_f32("VelocityX", nan(p.velocity_x))
        .set_f32("VelocityY", nan(p.velocity_y))
        .set_f32("Yaw", nan(p.yaw));
    let optional = [
        ("SessionLapsRemainEx", p.session_laps_remain),
        ("PlayerCarMyIncidentCount", p.incidents),
        ("PlayerCarPitSvStatus", p.pit_sv_status),
        ("TireSetsUsed", p.tire_sets_used),
        ("TrackWetness", p.track_wetness),
    ];
    for (name, value) in optional {
        if let Some(value) = value {
            row.set_i32(name, value);
        }
    }
    let f = &frame.field;
    for ix in 0..MAX_CARS {
        let i = |v: &[i32]| v.get(ix).copied().unwrap_or_default();
        let x = |v: &[f32]| v.get(ix).copied().unwrap_or_default();
        row.set_i32_at("CarIdxLap", ix, i(&f.lap))
            .set_i32_at("CarIdxLapCompleted", ix, i(&f.lap_completed))
            .set_f32_at("CarIdxLapDistPct", ix, x(&f.lap_dist_pct))
            .set_i32_at("CarIdxPosition", ix, i(&f.position))
            .set_i32_at("CarIdxClassPosition", ix, i(&f.class_position))
            .set_f32_at("CarIdxEstTime", ix, x(&f.est_time))
            .set_f32_at("CarIdxF2Time", ix, x(&f.f2_time))
            .set_f32_at("CarIdxLastLapTime", ix, x(&f.last_lap_time))
            .set_f32_at("CarIdxBestLapTime", ix, x(&f.best_lap_time))
            .set_bool_at(
                "CarIdxOnPitRoad",
                ix,
                f.on_pit_road.get(ix).copied().unwrap_or_default(),
            )
            .set_i32_at(
                "CarIdxTrackSurface",
                ix,
                surface_raw(f.track_surface.get(ix).copied().unwrap_or_default()),
            );
    }
}

/// The SDK's `irsdk_TrkLoc` value of a surface (inverse of
/// [`TrackSurface::from_raw`]).
fn surface_raw(surface: TrackSurface) -> i32 {
    match surface {
        TrackSurface::NotInWorld => -1,
        TrackSurface::OffTrack => 0,
        TrackSurface::InPitStall => 1,
        TrackSurface::ApproachingPits => 2,
        TrackSurface::OnTrack => 3,
    }
}
