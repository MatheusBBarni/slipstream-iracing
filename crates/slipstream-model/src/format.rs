//! Units (PLAT-25) and text formatters shared by every widget.
//!
//! Formatters return `--` for a missing value: a tile never shows a wrong
//! value.

use std::fmt::Write as _;

/// Placeholder for a value the car or session does not publish.
pub const MISSING: &str = "--";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum SpeedUnit {
    #[default]
    Kph,
    Mph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum FuelUnit {
    #[default]
    Litres,
    Gallons,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub enum TempUnit {
    #[default]
    Celsius,
    Fahrenheit,
}

/// The user's unit choice, overridable per widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct Units {
    pub speed: SpeedUnit,
    pub fuel: FuelUnit,
    pub temp: TempUnit,
}

impl Units {
    pub const METRIC: Self = Self {
        speed: SpeedUnit::Kph,
        fuel: FuelUnit::Litres,
        temp: TempUnit::Celsius,
    };
    pub const IMPERIAL: Self = Self {
        speed: SpeedUnit::Mph,
        fuel: FuelUnit::Gallons,
        temp: TempUnit::Fahrenheit,
    };

    /// Speed from m/s.
    pub fn speed(self, metres_per_second: f32) -> f32 {
        match self.speed {
            SpeedUnit::Kph => metres_per_second * 3.6,
            SpeedUnit::Mph => metres_per_second * 2.236_936,
        }
    }

    pub fn speed_label(self) -> &'static str {
        match self.speed {
            SpeedUnit::Kph => "km/h",
            SpeedUnit::Mph => "mph",
        }
    }

    /// Fuel from litres.
    pub fn fuel(self, litres: f32) -> f32 {
        match self.fuel {
            FuelUnit::Litres => litres,
            FuelUnit::Gallons => litres * 0.264_172,
        }
    }

    pub fn fuel_label(self) -> &'static str {
        match self.fuel {
            FuelUnit::Litres => "L",
            FuelUnit::Gallons => "gal",
        }
    }

    /// Temperature from Celsius.
    pub fn temp(self, celsius: f32) -> f32 {
        match self.temp {
            TempUnit::Celsius => celsius,
            TempUnit::Fahrenheit => celsius * 9.0 / 5.0 + 32.0,
        }
    }

    pub fn temp_label(self) -> &'static str {
        match self.temp {
            TempUnit::Celsius => "°C",
            TempUnit::Fahrenheit => "°F",
        }
    }
}

/// Converts a value labelled with a metric unit (`L`, `km/h`, `°C`) to the
/// user's units, returning the new value and label. DDU tiles carry free-text
/// unit labels; a label this does not know (or a non-finite value) returns
/// `None`, and the tile shows its value and label unchanged.
pub fn convert_labelled(units: Units, value: f64, unit: &str) -> Option<(f64, &'static str)> {
    if !value.is_finite() {
        return None;
    }
    let v = value as f32;
    let (converted, label) = match unit.trim() {
        "L" | "l" => (units.fuel(v), units.fuel_label()),
        "km/h" | "kph" => (units.speed(v / 3.6), units.speed_label()),
        "°C" | "C" => (units.temp(v), units.temp_label()),
        _ => return None,
    };
    Some((f64::from(converted), label))
}

fn finite(v: Option<f32>) -> Option<f32> {
    v.filter(|v| v.is_finite())
}

/// `1:47.522` (or `47.522` under a minute). `decimals` is 2 or 3.
pub fn lap_time(seconds: Option<f32>, decimals: usize) -> String {
    match finite(seconds).filter(|s| *s > 0.0) {
        Some(s) => lap_time_raw(s, decimals),
        None => MISSING.to_owned(),
    }
}

fn lap_time_raw(seconds: f32, decimals: usize) -> String {
    let decimals = decimals.clamp(0, 3);
    let scale = 10_u64.pow(decimals as u32);
    let total = (f64::from(seconds) * scale as f64).round() as u64;
    let frac = total % scale;
    let whole = total / scale;
    let (minutes, secs) = (whole / 60, whole % 60);
    let mut out = String::with_capacity(10);
    if minutes > 0 {
        let _ = write!(out, "{minutes}:{secs:02}");
    } else {
        let _ = write!(out, "{secs}");
    }
    if decimals > 0 {
        let _ = write!(out, ".{frac:0width$}", width = decimals);
    }
    out
}

/// `00:06:09` elapsed/remaining session time.
pub fn clock(seconds: Option<f64>) -> String {
    match seconds.filter(|s| s.is_finite() && *s >= 0.0) {
        Some(s) => {
            let total = s as u64;
            format!(
                "{:02}:{:02}:{:02}",
                total / 3600,
                (total / 60) % 60,
                total % 60
            )
        }
        None => MISSING.to_owned(),
    }
}

/// `0:47.41` duration with hundredths, for fuel time left.
pub fn duration_short(seconds: Option<f32>) -> String {
    match finite(seconds).filter(|s| *s >= 0.0) {
        Some(s) if s >= 3600.0 => clock(Some(f64::from(s))),
        Some(s) => lap_time_raw(s, 2),
        None => MISSING.to_owned(),
    }
}

/// Sim time of day (seconds since midnight) as `12:42`.
pub fn time_of_day(seconds: Option<f32>) -> String {
    match finite(seconds).filter(|s| *s >= 0.0) {
        Some(s) => {
            let total = s as u64 % 86_400;
            format!("{:02}:{:02}", total / 3600, (total / 60) % 60)
        }
        None => MISSING.to_owned(),
    }
}

/// Signed delta: `+0.166` / `-1.690`.
pub fn delta(seconds: Option<f32>, decimals: usize) -> String {
    match finite(seconds) {
        Some(s) => {
            let d = decimals.clamp(1, 3);
            let sign = if s >= 0.0 { '+' } else { '-' };
            format!("{sign}{:.d$}", s.abs())
        }
        None => MISSING.to_owned(),
    }
}

/// Gap shown in standings and relative: `1.8`, `40.8`, `1m7s` above a minute.
pub fn gap(seconds: Option<f32>) -> String {
    match finite(seconds) {
        Some(s) => {
            let a = s.abs();
            if a >= 60.0 {
                let total = a.round() as u64;
                format!("{}m{}s", total / 60, total % 60)
            } else {
                format!("{a:.1}")
            }
        }
        None => MISSING.to_owned(),
    }
}

/// iRating as `1.2k`; under 1000 as is.
pub fn irating(rating: i32) -> String {
    if rating <= 0 {
        MISSING.to_owned()
    } else if rating >= 1000 {
        format!("{:.1}k", f64::from(rating) / 1000.0)
    } else {
        rating.to_string()
    }
}

/// Number with fixed decimals, `--` when missing.
pub fn number(value: Option<f32>, decimals: usize) -> String {
    match finite(value) {
        Some(v) => format!("{v:.decimals$}"),
        None => MISSING.to_owned(),
    }
}

/// Gear glyph: R, N, 1-9.
pub fn gear(gear: i32) -> String {
    match gear {
        g if g < 0 => "R".to_owned(),
        0 => "N".to_owned(),
        g => g.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labelled_metric_values_follow_the_users_units() {
        let (gal, label) = convert_labelled(Units::IMPERIAL, 10.0, "L").unwrap();
        assert_eq!(label, "gal");
        assert!((gal - 2.641_72).abs() < 1e-3);
        let (mph, label) = convert_labelled(Units::IMPERIAL, 100.0, "km/h").unwrap();
        assert_eq!(label, "mph");
        assert!((mph - 62.137).abs() < 1e-2);
        let (f, _) = convert_labelled(Units::IMPERIAL, 100.0, "°C").unwrap();
        assert!((f - 212.0).abs() < 1e-3);
        let (l, label) = convert_labelled(Units::METRIC, 21.5, "L").unwrap();
        assert_eq!((label, (l - 21.5).abs() < 1e-5), ("L", true));
        assert_eq!(convert_labelled(Units::IMPERIAL, 3.0, "bar"), None);
        assert_eq!(convert_labelled(Units::IMPERIAL, f64::NAN, "L"), None);
    }

    #[test]
    fn lap_times() {
        assert_eq!(lap_time(Some(107.522), 3), "1:47.522");
        assert_eq!(lap_time(Some(14.578), 3), "14.578");
        assert_eq!(lap_time(Some(59.9996), 3), "1:00.000");
        assert_eq!(lap_time(Some(107.522), 2), "1:47.52");
        assert_eq!(lap_time(None, 3), "--");
        assert_eq!(lap_time(Some(-1.0), 3), "--");
        assert_eq!(lap_time(Some(f32::NAN), 3), "--");
    }

    #[test]
    fn clocks_and_durations() {
        assert_eq!(clock(Some(369.0)), "00:06:09");
        assert_eq!(time_of_day(Some(45_720.0)), "12:42");
        assert_eq!(duration_short(Some(47.41)), "47.41");
        assert_eq!(duration_short(Some(97.5)), "1:37.50");
    }

    #[test]
    fn deltas_and_gaps() {
        assert_eq!(delta(Some(0.166), 3), "+0.166");
        assert_eq!(delta(Some(-1.69), 3), "-1.690");
        assert_eq!(gap(Some(40.83)), "40.8");
        assert_eq!(gap(Some(-67.0)), "1m7s");
        assert_eq!(gap(None), "--");
    }

    #[test]
    fn misc() {
        assert_eq!(irating(1234), "1.2k");
        assert_eq!(irating(812), "812");
        assert_eq!(irating(0), "--");
        assert_eq!(gear(-1), "R");
        assert_eq!(gear(0), "N");
        assert_eq!(gear(3), "3");
        assert!((Units::IMPERIAL.speed(10.0) - 22.369).abs() < 0.01);
        assert!((Units::METRIC.speed(10.0) - 36.0).abs() < 1e-4);
        assert!((Units::IMPERIAL.temp(21.0) - 69.8).abs() < 1e-4);
    }
}
