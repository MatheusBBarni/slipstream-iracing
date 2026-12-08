//! Value formatting for tiles. Missing values always render as [`MISSING`].

use serde::{Deserialize, Serialize};

use crate::binding::TileValue;

/// Text shown for a value the car does not publish or that could not be computed.
pub const MISSING: &str = "--";

/// Decimal places are capped at this value.
pub const MAX_DECIMALS: u8 = 6;

/// Magnitudes at or above this are shown in scientific notation instead of a long digit run.
const SCIENTIFIC_THRESHOLD: f64 = 1e12;

/// How a tile formats its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatKind {
    /// Fixed decimal places, e.g. `0.81`.
    #[default]
    Number,
    /// Seconds as `m:ss.SSS`, e.g. `107.522` → `1:47.522`. `decimals` sets the fraction digits.
    LapTime,
    /// Seconds as `h:mm:ss`, e.g. `2530` → `0:42:10`. `decimals` adds fraction digits.
    Duration,
    /// Thousands suffix, e.g. `1234` → `1.2k`, `2_500_000` → `2.5M`.
    KSuffix,
    /// Rounded to a whole number; `decimals` is ignored.
    Integer,
    /// A fraction shown as a percentage, e.g. `0.81` → `81%`.
    Percent,
}

/// Value format: decimal places and kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ValueFormat {
    /// Decimal places (capped at [`MAX_DECIMALS`]).
    pub decimals: u8,
    /// Format kind.
    pub kind: FormatKind,
}

impl Default for ValueFormat {
    fn default() -> Self {
        Self::number(1)
    }
}

impl ValueFormat {
    /// Creates a format.
    #[must_use]
    pub const fn new(kind: FormatKind, decimals: u8) -> Self {
        Self { decimals, kind }
    }

    /// A plain number with `decimals` places.
    #[must_use]
    pub const fn number(decimals: u8) -> Self {
        Self::new(FormatKind::Number, decimals)
    }

    /// A whole number.
    #[must_use]
    pub const fn integer() -> Self {
        Self::new(FormatKind::Integer, 0)
    }

    /// A lap time `m:ss.SSS`.
    #[must_use]
    pub const fn lap_time() -> Self {
        Self::new(FormatKind::LapTime, 3)
    }

    /// A duration `h:mm:ss`.
    #[must_use]
    pub const fn duration() -> Self {
        Self::new(FormatKind::Duration, 0)
    }

    /// A thousands-suffixed number with `decimals` places.
    #[must_use]
    pub const fn k_suffix(decimals: u8) -> Self {
        Self::new(FormatKind::KSuffix, decimals)
    }

    /// A percentage of a fraction with `decimals` places.
    #[must_use]
    pub const fn percent(decimals: u8) -> Self {
        Self::new(FormatKind::Percent, decimals)
    }

    /// Formats `value` with this format. See [`format()`].
    #[must_use]
    pub fn apply(&self, value: f64) -> String {
        format(value, self)
    }
}

/// Formats `value`. Non-finite values render as [`MISSING`].
#[must_use]
pub fn format(value: f64, format: &ValueFormat) -> String {
    if !value.is_finite() {
        return MISSING.to_owned();
    }
    let decimals = usize::from(format.decimals.min(MAX_DECIMALS));
    match format.kind {
        FormatKind::Number => fixed(value, decimals),
        FormatKind::Integer => fixed(value, 0),
        FormatKind::Percent => {
            let mut text = fixed(value * 100.0, decimals);
            if text != MISSING {
                text.push('%');
            }
            text
        }
        FormatKind::KSuffix => k_suffix(value, decimals),
        FormatKind::LapTime => clock(value, decimals, false),
        FormatKind::Duration => clock(value, decimals, true),
    }
}

/// Formats a resolved tile value; [`TileValue::Missing`] and [`TileValue::Invalid`] render as
/// [`MISSING`].
#[must_use]
pub fn format_tile_value(value: &TileValue, format: &ValueFormat) -> String {
    match value {
        TileValue::Value(v) => self::format(*v, format),
        TileValue::Missing | TileValue::Invalid(_) => MISSING.to_owned(),
    }
}

/// Formats a gear value: `-1` (or any negative) → `R`, `0` → `N`, `1..=99` → the number.
#[must_use]
pub fn format_gear(value: f64) -> String {
    if !value.is_finite() {
        return MISSING.to_owned();
    }
    let gear = value.round();
    if gear < 0.0 {
        "R".to_owned()
    } else if gear == 0.0 {
        "N".to_owned()
    } else if gear < 100.0 {
        format!("{gear:.0}")
    } else {
        MISSING.to_owned()
    }
}

fn fixed(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return MISSING.to_owned();
    }
    if value.abs() >= SCIENTIFIC_THRESHOLD {
        return format!("{value:.2e}");
    }
    let text = format!("{value:.decimals$}");
    // Avoid "-0.0" when a small negative value rounds to zero.
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_owned(),
        _ => text,
    }
}

fn round_to(value: f64, decimals: usize) -> f64 {
    let scale = 10f64.powi(i32::from(u8::try_from(decimals).unwrap_or(MAX_DECIMALS)));
    (value * scale).round() / scale
}

fn k_suffix(value: f64, decimals: usize) -> String {
    const UNITS: [(f64, &str); 4] = [(1.0, ""), (1e3, "k"), (1e6, "M"), (1e9, "G")];
    let abs = value.abs();
    if abs >= SCIENTIFIC_THRESHOLD {
        return fixed(value, decimals);
    }
    let mut index = UNITS
        .iter()
        .rposition(|(threshold, _)| abs >= *threshold)
        .unwrap_or(0);
    // Below 1000 the plain number is shown with the same number of decimals.
    let mut scaled = round_to(abs / UNITS[index].0, decimals);
    // 999.96 with one decimal rounds to 1000.0: move to the next unit.
    if scaled >= 1000.0 && index + 1 < UNITS.len() {
        index += 1;
        scaled = round_to(abs / UNITS[index].0, decimals);
    }
    let sign = if value < 0.0 && scaled != 0.0 {
        "-"
    } else {
        ""
    };
    format!("{sign}{scaled:.decimals$}{}", UNITS[index].1)
}

/// Largest duration shown as a clock (about 31 years); beyond it the raw seconds are shown.
const MAX_CLOCK_SECONDS: f64 = 1e9;

fn clock(value: f64, decimals: usize, hours: bool) -> String {
    let abs = value.abs();
    if abs >= MAX_CLOCK_SECONDS {
        return fixed(value, decimals);
    }
    let scale = 10u64.pow(u32::from(u8::try_from(decimals).unwrap_or(MAX_DECIMALS)));
    // abs is finite, non-negative and below 1e9, so abs * 10^6 fits in u64.
    let total = (abs * scale as f64).round() as u64;
    let fraction = total % scale;
    let seconds = total / scale;
    let mut text = String::new();
    if value < 0.0 && total != 0 {
        text.push('-');
    }
    if hours {
        text.push_str(&format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        ));
    } else {
        text.push_str(&format!("{}:{:02}", seconds / 60, seconds % 60));
    }
    if decimals > 0 {
        text.push_str(&format!(".{fraction:0decimals$}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lap_time_formats_minutes_seconds_millis() {
        assert_eq!(format(107.522, &ValueFormat::lap_time()), "1:47.522");
    }

    #[test]
    fn lap_time_under_a_minute_keeps_zero_minutes() {
        assert_eq!(format(47.5, &ValueFormat::lap_time()), "0:47.500");
    }

    #[test]
    fn lap_time_rounding_carries_into_minutes() {
        assert_eq!(format(119.9996, &ValueFormat::lap_time()), "2:00.000");
    }

    #[test]
    fn negative_lap_time_has_sign() {
        assert_eq!(
            format(-1.234, &ValueFormat::new(FormatKind::LapTime, 3)),
            "-0:01.234"
        );
    }

    #[test]
    fn duration_formats_hours_minutes_seconds() {
        assert_eq!(format(2530.4, &ValueFormat::duration()), "0:42:10");
        assert_eq!(format(3723.0, &ValueFormat::duration()), "1:02:03");
    }

    #[test]
    fn duration_with_decimals() {
        assert_eq!(
            format(61.25, &ValueFormat::new(FormatKind::Duration, 1)),
            "0:01:01.3"
        );
    }

    #[test]
    fn k_suffix_formats_thousands() {
        assert_eq!(format(1234.0, &ValueFormat::k_suffix(1)), "1.2k");
        assert_eq!(format(2_500_000.0, &ValueFormat::k_suffix(1)), "2.5M");
        assert_eq!(format(-1500.0, &ValueFormat::k_suffix(1)), "-1.5k");
    }

    #[test]
    fn k_suffix_below_thousand_is_plain() {
        assert_eq!(format(850.0, &ValueFormat::k_suffix(0)), "850");
    }

    #[test]
    fn k_suffix_rounding_moves_to_next_unit() {
        assert_eq!(format(999_960.0, &ValueFormat::k_suffix(1)), "1.0M");
        assert_eq!(format(999.96, &ValueFormat::k_suffix(1)), "1.0k");
    }

    #[test]
    fn number_uses_decimals() {
        assert_eq!(format(0.8149, &ValueFormat::number(2)), "0.81");
        assert_eq!(format(52.55, &ValueFormat::number(0)), "53");
    }

    #[test]
    fn number_never_shows_negative_zero() {
        assert_eq!(format(-0.001, &ValueFormat::number(1)), "0.0");
    }

    #[test]
    fn huge_number_uses_scientific_notation() {
        assert_eq!(format(1.5e20, &ValueFormat::number(1)), "1.50e20");
    }

    #[test]
    fn integer_rounds() {
        assert_eq!(format(7.6, &ValueFormat::integer()), "8");
    }

    #[test]
    fn percent_scales_fraction() {
        assert_eq!(format(0.81, &ValueFormat::percent(0)), "81%");
        assert_eq!(format(0.525, &ValueFormat::percent(1)), "52.5%");
    }

    #[test]
    fn non_finite_is_missing() {
        assert_eq!(format(f64::NAN, &ValueFormat::number(1)), MISSING);
        assert_eq!(format(f64::INFINITY, &ValueFormat::lap_time()), MISSING);
    }

    #[test]
    fn missing_and_invalid_tile_values_render_dashes() {
        let fmt = ValueFormat::number(1);
        assert_eq!(format_tile_value(&TileValue::Missing, &fmt), MISSING);
        assert_eq!(
            format_tile_value(&TileValue::Invalid("bad".to_owned()), &fmt),
            MISSING
        );
        assert_eq!(format_tile_value(&TileValue::Value(1.25), &fmt), "1.2");
    }

    #[test]
    fn decimals_are_capped() {
        assert_eq!(format(1.0, &ValueFormat::number(200)), "1.000000");
    }

    #[test]
    fn gear_glyphs() {
        assert_eq!(format_gear(-1.0), "R");
        assert_eq!(format_gear(0.0), "N");
        assert_eq!(format_gear(4.0), "4");
        assert_eq!(format_gear(f64::NAN), MISSING);
    }
}
