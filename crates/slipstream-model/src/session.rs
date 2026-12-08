//! Typed view of the iRacing session YAML (`WeekendInfo`, `DriverInfo`,
//! `SessionInfo`), parsed with `serde_yaml_ng`.
//!
//! Only the fields Slipstream uses are typed. Every field is optional or
//! defaulted, and numbers that iRacing writes with units (`"3.70 km"`,
//! `"72.00 kph"`, `"1800.0000 sec"`) or as hex (`0xffda59`) are parsed
//! leniently, so a malformed or partial YAML never fails the whole session
//! (NFR-12).

use serde::{Deserialize, Deserializer};

use crate::input::MAX_CARS;

#[derive(Debug, thiserror::Error)]
pub enum SessionParseError {
    #[error("session YAML is not valid: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
}

/// Session type, as in PRD PLAT-03.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize)]
pub enum SessionType {
    Race,
    LoneQualify,
    OpenQualify,
    Practice,
    OfflineTesting,
    Warmup,
    #[default]
    Unknown,
}

impl SessionType {
    /// Maps the YAML `SessionType` string.
    pub fn from_yaml(raw: &str) -> Self {
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "race" => Self::Race,
            "lone qualify" => Self::LoneQualify,
            "open qualify" | "qualify" => Self::OpenQualify,
            "practice" => Self::Practice,
            "offline testing" => Self::OfflineTesting,
            "warmup" => Self::Warmup,
            _ if lower.contains("qualif") => Self::OpenQualify,
            _ if lower.contains("race") || lower.contains("heat") => Self::Race,
            _ if lower.contains("practice") => Self::Practice,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Race => "Race",
            Self::LoneQualify => "Qualify",
            Self::OpenQualify => "Qualify",
            Self::Practice => "Practice",
            Self::OfflineTesting => "Testing",
            Self::Warmup => "Warmup",
            Self::Unknown => "Session",
        }
    }

    pub fn is_race(self) -> bool {
        self == Self::Race
    }
}

/// The parsed session YAML.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SessionInfo {
    pub weekend_info: WeekendInfo,
    pub driver_info: DriverInfo,
    pub session_info: SessionList,
}

impl SessionInfo {
    pub fn from_yaml(yaml: &str) -> Result<Self, SessionParseError> {
        Ok(serde_yaml_ng::from_str(&sanitise_yaml(yaml))?)
    }

    /// The session with the given `SessionNum`.
    pub fn session(&self, num: i32) -> Option<&SessionEntry> {
        self.session_info
            .sessions
            .iter()
            .find(|s| s.session_num == num)
    }

    /// The driver entry in car slot `car_ix`.
    pub fn driver(&self, car_ix: usize) -> Option<&DriverEntry> {
        self.driver_info
            .drivers
            .iter()
            .find(|d| usize::try_from(d.car_idx).ok() == Some(car_ix))
    }

    /// The player's car slot, if it is a valid index.
    pub fn player_car_ix(&self) -> Option<usize> {
        usize::try_from(self.driver_info.driver_car_idx)
            .ok()
            .filter(|ix| *ix < MAX_CARS)
    }
}

/// iRacing writes driver names unquoted; a name with `: ` or a leading
/// special character can break YAML. Quote `UserName`, `TeamName` and similar
/// free-text values before parsing.
fn sanitise_yaml(yaml: &str) -> String {
    const FREE_TEXT_KEYS: [&str; 6] = [
        "UserName:",
        "TeamName:",
        "AbbrevName:",
        "Initials:",
        "CarDesignStr:",
        "ClubName:",
    ];
    let mut out = String::with_capacity(yaml.len() + 256);
    for line in yaml.lines() {
        let trimmed = line.trim_start();
        let key = FREE_TEXT_KEYS.iter().find(|k| trimmed.starts_with(**k));
        match key {
            Some(key) => {
                let indent = &line[..line.len() - trimmed.len()];
                let value = trimmed[key.len()..].trim();
                let already_quoted =
                    value.starts_with('"') && value.ends_with('"') && value.len() > 1;
                if value.is_empty() || already_quoted {
                    out.push_str(line);
                } else {
                    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
                    out.push_str(indent);
                    out.push_str(key);
                    out.push_str(" \"");
                    out.push_str(&escaped);
                    out.push('"');
                }
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct WeekendInfo {
    #[serde(rename = "TrackID", deserialize_with = "lenient_i32")]
    pub track_id: i32,
    pub track_name: String,
    pub track_display_name: String,
    pub track_config_name: String,
    /// `"3.70 km"` in the YAML; kilometres here.
    #[serde(deserialize_with = "lenient_f32")]
    pub track_length: f32,
    /// `"72.00 kph"` in the YAML; km/h here.
    #[serde(deserialize_with = "lenient_f32")]
    pub track_pit_speed_limit: f32,
    pub event_type: String,
    #[serde(deserialize_with = "lenient_i32")]
    pub num_car_classes: i32,
}

impl WeekendInfo {
    pub fn track_length_m(&self) -> f32 {
        self.track_length * 1000.0
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DriverInfo {
    #[serde(deserialize_with = "lenient_i32")]
    pub driver_car_idx: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub pace_car_idx: i32,
    #[serde(deserialize_with = "lenient_f32")]
    pub driver_car_red_line: f32,
    #[serde(rename = "DriverCarSLFirstRPM", deserialize_with = "lenient_f32")]
    pub driver_car_sl_first_rpm: f32,
    #[serde(rename = "DriverCarSLShiftRPM", deserialize_with = "lenient_f32")]
    pub driver_car_sl_shift_rpm: f32,
    #[serde(rename = "DriverCarSLLastRPM", deserialize_with = "lenient_f32")]
    pub driver_car_sl_last_rpm: f32,
    #[serde(rename = "DriverCarSLBlinkRPM", deserialize_with = "lenient_f32")]
    pub driver_car_sl_blink_rpm: f32,
    #[serde(deserialize_with = "lenient_f32")]
    pub driver_car_fuel_max_ltr: f32,
    /// 0..1 fraction of the tank that may be filled.
    #[serde(deserialize_with = "lenient_f32")]
    pub driver_car_max_fuel_pct: f32,
    #[serde(deserialize_with = "lenient_f32")]
    pub driver_car_fuel_kg_per_ltr: f32,
    #[serde(deserialize_with = "lenient_f32")]
    pub driver_car_est_lap_time: f32,
    #[serde(deserialize_with = "lenient_f32")]
    pub driver_pit_trk_pct: f32,
    pub drivers: Vec<DriverEntry>,
}

impl DriverInfo {
    /// Usable tank capacity in litres, if the YAML publishes it.
    pub fn tank_capacity(&self) -> Option<f32> {
        let max_pct = if self.driver_car_max_fuel_pct > 0.0 {
            self.driver_car_max_fuel_pct.min(1.0)
        } else {
            1.0
        };
        (self.driver_car_fuel_max_ltr > 0.0).then_some(self.driver_car_fuel_max_ltr * max_pct)
    }

    pub fn fuel_kg_per_ltr(&self) -> f32 {
        if self.driver_car_fuel_kg_per_ltr > 0.0 {
            self.driver_car_fuel_kg_per_ltr
        } else {
            0.75
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DriverEntry {
    #[serde(deserialize_with = "lenient_i32")]
    pub car_idx: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub user_name: String,
    #[serde(deserialize_with = "lenient_string")]
    pub abbrev_name: String,
    #[serde(rename = "UserID", deserialize_with = "lenient_i32")]
    pub user_id: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub team_name: String,
    #[serde(deserialize_with = "lenient_string")]
    pub car_number: String,
    pub car_path: String,
    #[serde(rename = "CarID", deserialize_with = "lenient_i32")]
    pub car_id: i32,
    #[serde(rename = "CarClassID", deserialize_with = "lenient_i32")]
    pub car_class_id: i32,
    pub car_screen_name: String,
    pub car_screen_name_short: String,
    pub car_class_short_name: String,
    #[serde(deserialize_with = "lenient_color")]
    pub car_class_color: u32,
    #[serde(deserialize_with = "lenient_f32")]
    pub car_class_est_lap_time: f32,
    #[serde(deserialize_with = "lenient_i32")]
    pub car_is_pace_car: i32,
    #[serde(rename = "CarIsAI", deserialize_with = "lenient_i32")]
    pub car_is_ai: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub is_spectator: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub i_rating: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub lic_level: i32,
    #[serde(deserialize_with = "lenient_string")]
    pub lic_string: String,
    #[serde(deserialize_with = "lenient_color")]
    pub lic_color: u32,
    #[serde(deserialize_with = "lenient_i32")]
    pub cur_driver_incident_count: i32,
}

impl DriverEntry {
    pub fn car_ix(&self) -> Option<usize> {
        usize::try_from(self.car_idx)
            .ok()
            .filter(|ix| *ix < MAX_CARS)
    }

    /// Pace car and spectators never appear in Standings or Relative.
    pub fn is_competitor(&self) -> bool {
        self.car_is_pace_car == 0 && self.is_spectator == 0 && self.car_ix().is_some()
    }

    /// Licence class letter, e.g. `"A"` from `"A 4.40"`.
    pub fn licence_class(&self) -> &str {
        self.lic_string.split_whitespace().next().unwrap_or("")
    }

    /// Safety rating, e.g. `"4.40"` from `"A 4.40"`.
    pub fn safety_rating(&self) -> &str {
        self.lic_string.split_whitespace().nth(1).unwrap_or("")
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SessionList {
    pub sessions: Vec<SessionEntry>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SessionEntry {
    #[serde(deserialize_with = "lenient_i32")]
    pub session_num: i32,
    /// `"unlimited"` or a lap count.
    #[serde(deserialize_with = "lenient_opt_i32")]
    pub session_laps: Option<i32>,
    /// `"unlimited"` or `"1800.0000 sec"`.
    #[serde(deserialize_with = "lenient_opt_f64")]
    pub session_time: Option<f64>,
    pub session_type: String,
    pub session_name: String,
    #[serde(deserialize_with = "null_as_default")]
    pub results_positions: Vec<ResultPosition>,
    #[serde(deserialize_with = "null_as_default")]
    pub results_fastest_lap: Vec<FastestLapEntry>,
}

impl SessionEntry {
    pub fn kind(&self) -> SessionType {
        SessionType::from_yaml(&self.session_type)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ResultPosition {
    #[serde(deserialize_with = "lenient_i32")]
    pub position: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub class_position: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub car_idx: i32,
    #[serde(deserialize_with = "lenient_f32")]
    pub fastest_time: f32,
    #[serde(deserialize_with = "lenient_f32")]
    pub last_time: f32,
    #[serde(deserialize_with = "lenient_i32")]
    pub laps_complete: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub incidents: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub reason_out_id: i32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
#[non_exhaustive]
pub struct FastestLapEntry {
    #[serde(deserialize_with = "lenient_i32")]
    pub car_idx: i32,
    #[serde(deserialize_with = "lenient_i32")]
    pub fastest_lap: i32,
    #[serde(deserialize_with = "lenient_f32")]
    pub fastest_time: f32,
}

// ---------------------------------------------------------------------------
// Lenient scalar parsing
// ---------------------------------------------------------------------------

/// Leading number of a string such as `"3.70 km"`, `"-1"` or `"0x0153db"`.
fn leading_number(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(hex.trim(), 16).ok().map(|v| v as f64);
    }
    let end = s
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || ((*c == '-' || *c == '+') && *i == 0)))
        .map_or(s.len(), |(i, _)| i);
    s[..end].parse::<f64>().ok()
}

fn value_to_f64(value: &serde_yaml_ng::Value) -> Option<f64> {
    use serde_yaml_ng::Value;
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => leading_number(s),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

fn lenient_f64_opt<'de, D: Deserializer<'de>>(de: D) -> Result<Option<f64>, D::Error> {
    let value = serde_yaml_ng::Value::deserialize(de)?;
    Ok(value_to_f64(&value).filter(|v| v.is_finite()))
}

fn lenient_f32<'de, D: Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    Ok(lenient_f64_opt(de)?.map_or(0.0, |v| v as f32))
}

fn lenient_i32<'de, D: Deserializer<'de>>(de: D) -> Result<i32, D::Error> {
    Ok(lenient_f64_opt(de)?.map_or(0, clamp_i32))
}

fn lenient_opt_i32<'de, D: Deserializer<'de>>(de: D) -> Result<Option<i32>, D::Error> {
    Ok(lenient_f64_opt(de)?.map(clamp_i32))
}

fn lenient_opt_f64<'de, D: Deserializer<'de>>(de: D) -> Result<Option<f64>, D::Error> {
    lenient_f64_opt(de)
}

fn lenient_color<'de, D: Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    Ok(lenient_f64_opt(de)?.map_or(0, |v| v.clamp(0.0, f64::from(u32::MAX)) as u32))
}

fn lenient_string<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    use serde_yaml_ng::Value;
    let value = Value::deserialize(de)?;
    Ok(match value {
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    })
}

fn null_as_default<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(de)?.unwrap_or_default())
}

fn clamp_i32(v: f64) -> i32 {
    v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
---
WeekendInfo:
 TrackName: okayama full
 TrackID: 166
 TrackLength: 3.70 km
 TrackDisplayName: Okayama International Circuit
 TrackConfigName: Full Course
 TrackPitSpeedLimit: 60.00 kph
 EventType: Race
DriverInfo:
 DriverCarIdx: 1
 PaceCarIdx: 0
 DriverCarRedLine: 7300.000
 DriverCarSLFirstRPM: 5500.000
 DriverCarSLShiftRPM: 6800.000
 DriverCarSLLastRPM: 7000.000
 DriverCarSLBlinkRPM: 7200.000
 DriverCarFuelMaxLtr: 45.000
 DriverCarMaxFuelPct: 1.000
 DriverCarEstLapTime: 107.5000
 DriverPitTrkPct: 0.051
 Drivers:
 - CarIdx: 0
   UserName: Pace Car
   CarIsPaceCar: 1
   CarNumber: "0"
 - CarIdx: 1
   UserName: Driver: With Colon
   UserID: 12345
   CarNumber: "11"
   CarScreenNameShort: MX-5 Cup
   CarClassShortName: MX5 Cup
   CarClassColor: 0xffda59
   IRating: 1312
   LicString: A 4.40
   LicColor: 0x0153db
SessionInfo:
 Sessions:
 - SessionNum: 0
   SessionLaps: unlimited
   SessionTime: 1800.0000 sec
   SessionType: Practice
   ResultsPositions:
 - SessionNum: 1
   SessionLaps: 12
   SessionTime: unlimited
   SessionType: Race
   ResultsPositions:
   - Position: 1
     ClassPosition: 0
     CarIdx: 1
     FastestTime: 107.522
     LapsComplete: 3
"#;

    #[test]
    fn parses_units_hex_and_unlimited() {
        let info = SessionInfo::from_yaml(SAMPLE).unwrap();
        assert_eq!(info.weekend_info.track_id, 166);
        assert!((info.weekend_info.track_length - 3.70).abs() < 1e-6);
        assert!((info.weekend_info.track_pit_speed_limit - 60.0).abs() < 1e-6);
        assert_eq!(info.player_car_ix(), Some(1));
        let me = info.driver(1).unwrap();
        assert_eq!(me.user_name, "Driver: With Colon");
        assert_eq!(me.car_class_color, 0xffda59);
        assert_eq!(me.licence_class(), "A");
        assert_eq!(me.safety_rating(), "4.40");
        assert!(!info.driver(0).unwrap().is_competitor());
        let practice = info.session(0).unwrap();
        assert_eq!(practice.session_laps, None);
        assert_eq!(practice.session_time, Some(1800.0));
        assert!(practice.results_positions.is_empty());
        let race = info.session(1).unwrap();
        assert_eq!(race.kind(), SessionType::Race);
        assert_eq!(race.session_laps, Some(12));
        assert_eq!(race.results_positions.len(), 1);
        assert_eq!(info.driver_info.tank_capacity(), Some(45.0));
    }

    #[test]
    fn garbage_yaml_is_an_error_not_a_panic() {
        assert!(SessionInfo::from_yaml("WeekendInfo: [unclosed").is_err());
        let empty = SessionInfo::from_yaml("").unwrap_or_default();
        assert!(empty.driver_info.drivers.is_empty());
    }

    #[test]
    fn leading_number_variants() {
        assert_eq!(leading_number("3.70 km"), Some(3.70));
        assert_eq!(leading_number("-1"), Some(-1.0));
        assert_eq!(leading_number("0xff"), Some(255.0));
        assert_eq!(leading_number("unlimited"), None);
    }
}
