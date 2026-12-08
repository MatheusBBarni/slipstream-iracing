//! Tile kinds (PRD "DDU composer" tile table).

use serde::{Deserialize, Serialize};

use crate::binding::{Binding, CompiledBinding, TileValue};
use crate::colour::{Colour, ColourRole, ColourRule, CompiledRules, TileStyle};
use crate::expr::ValueSource;
use crate::format::{ValueFormat, format_tile_value};

/// Default update rate of value-like tiles (PRD "Update rates per consumer").
pub const VALUE_TILE_HZ: u32 = 10;
/// Default update rate of gear, RPM, bar and trace tiles.
pub const FAST_TILE_HZ: u32 = 60;
/// Default update rate of the delta bar.
pub const DELTA_TILE_HZ: u32 = 30;
/// Highest accepted per-tile update rate.
pub const MAX_TILE_HZ: u32 = 60;

/// One tile. Serialised with a `type` key, e.g. `type = "value"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Tile {
    /// Label + formatted value + unit.
    Value(ValueTile),
    /// Large gear glyph.
    Gear(GearTile),
    /// Horizontal or vertical bar.
    Bar(BarTile),
    /// LED row or RPM bar.
    ShiftLights(ShiftLightsTile),
    /// Sparkline or multi-series trace.
    Trace(TraceTile),
    /// Centred +/- bar.
    DeltaBar(DeltaBarTile),
    /// Static label.
    Text(TextTile),
    /// Empty cell.
    Spacer,
}

/// Where a binding sits inside a tile, for diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingSlot {
    /// The tile's main binding.
    Main,
    /// A bar's minimum.
    Min,
    /// A bar's maximum.
    Max,
    /// A trace series, by index.
    Series(usize),
}

impl Tile {
    /// The default update rate in Hz, or `None` for static tiles (text, spacer) that only
    /// change when their settings change.
    #[must_use]
    pub fn default_update_hz(&self) -> Option<u32> {
        match self {
            Self::Value(_) => Some(VALUE_TILE_HZ),
            Self::Gear(_) | Self::Bar(_) | Self::ShiftLights(_) | Self::Trace(_) => {
                Some(FAST_TILE_HZ)
            }
            Self::DeltaBar(_) => Some(DELTA_TILE_HZ),
            Self::Text(_) | Self::Spacer => None,
        }
    }

    /// Every binding of the tile with its slot.
    #[must_use]
    pub fn bindings(&self) -> Vec<(BindingSlot, &Binding)> {
        match self {
            Self::Value(tile) => vec![(BindingSlot::Main, &tile.binding)],
            Self::Gear(tile) => vec![(BindingSlot::Main, &tile.binding)],
            Self::Bar(tile) => {
                let mut out = vec![(BindingSlot::Main, &tile.binding)];
                if let BarLimit::Binding(binding) = &tile.min {
                    out.push((BindingSlot::Min, binding));
                }
                if let BarLimit::Binding(binding) = &tile.max {
                    out.push((BindingSlot::Max, binding));
                }
                out
            }
            Self::ShiftLights(tile) => vec![(BindingSlot::Main, &tile.rpm)],
            Self::Trace(tile) => tile
                .series
                .iter()
                .enumerate()
                .map(|(i, series)| (BindingSlot::Series(i), &series.binding))
                .collect(),
            Self::DeltaBar(tile) => vec![(BindingSlot::Main, &tile.binding)],
            Self::Text(_) | Self::Spacer => Vec::new(),
        }
    }

    /// The tile's colour rules (empty for tiles without them).
    #[must_use]
    pub fn colour_rules(&self) -> &[ColourRule] {
        match self {
            Self::Value(tile) => &tile.colour_rules,
            Self::Gear(tile) => &tile.colour_rules,
            Self::Bar(tile) => &tile.colour_rules,
            _ => &[],
        }
    }
}

/// Label + formatted value + unit, as "Fuel/Lap 0.81".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ValueTile {
    /// Label above the value.
    pub label: String,
    /// What to show.
    pub binding: Binding,
    /// How to format it.
    #[serde(default)]
    pub format: ValueFormat,
    /// Unit text after the value, e.g. `L`. Unit conversion is applied by the app before
    /// the value reaches the [`ValueSource`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Ordered colour rules; the first match wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour_rules: Vec<ColourRule>,
}

impl ValueTile {
    /// A value tile with the default format and no unit or rules.
    #[must_use]
    pub fn new(label: impl Into<String>, binding: Binding) -> Self {
        Self {
            label: label.into(),
            binding,
            format: ValueFormat::default(),
            unit: None,
            colour_rules: Vec::new(),
        }
    }

    /// Sets the format.
    #[must_use]
    pub fn with_format(mut self, format: ValueFormat) -> Self {
        self.format = format;
        self
    }

    /// Sets the unit text.
    #[must_use]
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Appends a colour rule.
    #[must_use]
    pub fn with_rule(mut self, rule: ColourRule) -> Self {
        self.colour_rules.push(rule);
        self
    }

    /// Parses the binding and rules once for repeated evaluation.
    #[must_use]
    pub fn compile(&self) -> CompiledValueTile {
        CompiledValueTile {
            binding: self.binding.compile(),
            rules: CompiledRules::compile(&self.colour_rules),
            format: self.format,
        }
    }
}

/// A [`ValueTile`] ready for evaluation at its update rate.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledValueTile {
    binding: CompiledBinding,
    rules: CompiledRules,
    format: ValueFormat,
}

/// What a value tile renders this frame.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ValueTileOutput {
    /// The resolved value. When [`TileValue::is_unavailable`], render a dimmed border.
    pub value: TileValue,
    /// Formatted text (`--` when unavailable).
    pub text: String,
    /// Colour-rule style.
    pub style: TileStyle,
}

impl CompiledValueTile {
    /// Evaluates the tile. Never panics.
    pub fn evaluate<S: ValueSource + ?Sized>(&self, source: &S) -> ValueTileOutput {
        let value = self.binding.resolve(source);
        ValueTileOutput {
            text: format_tile_value(&value, &self.format),
            style: self.rules.evaluate(source),
            value,
        }
    }

    /// The compiled binding (for diagnostics).
    #[must_use]
    pub fn binding(&self) -> &CompiledBinding {
        &self.binding
    }

    /// The compiled rules (for diagnostics).
    #[must_use]
    pub fn rules(&self) -> &CompiledRules {
        &self.rules
    }
}

/// Large gear glyph (R, N, 1-9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct GearTile {
    /// Gear source; defaults to the SDK `Gear` variable.
    pub binding: Binding,
    /// Colour the glyph by shift state (approaching, shift, over-rev).
    pub colour_by_shift_state: bool,
    /// Extra colour rules, applied when the shift state does not override.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colour_rules: Vec<ColourRule>,
}

impl Default for GearTile {
    fn default() -> Self {
        Self {
            binding: Binding::raw("Gear"),
            colour_by_shift_state: true,
            colour_rules: Vec::new(),
        }
    }
}

/// A bar limit: a fixed number or a binding (e.g. the car's redline from the session YAML,
/// published by the app as a derived metric). Serialised as a number or a binding table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BarLimit {
    /// Fixed value.
    Fixed(f64),
    /// Value from a binding.
    Binding(Binding),
}

impl BarLimit {
    /// Resolves the limit.
    pub fn resolve<S: ValueSource + ?Sized>(&self, source: &S) -> TileValue {
        match self {
            Self::Fixed(v) if v.is_finite() => TileValue::Value(*v),
            Self::Fixed(_) => TileValue::Missing,
            Self::Binding(binding) => binding.resolve(source),
        }
    }
}

/// Bar orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    /// Fills left to right.
    #[default]
    Horizontal,
    /// Fills bottom to top.
    Vertical,
}

/// A coloured zone of a bar, as fractions of its range (`0.0..=1.0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BarZone {
    /// Start, as a fraction of the range.
    pub from: f64,
    /// End, as a fraction of the range.
    pub to: f64,
    /// Fill colour inside the zone.
    pub colour: Colour,
}

impl BarZone {
    /// Creates a zone.
    #[must_use]
    pub fn new(from: f64, to: f64, colour: impl Into<Colour>) -> Self {
        Self {
            from,
            to,
            colour: colour.into(),
        }
    }
}

/// Horizontal or vertical bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BarTile {
    /// Optional label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Value to show.
    pub binding: Binding,
    /// Range minimum.
    pub min: BarLimit,
    /// Range maximum.
    pub max: BarLimit,
    /// Coloured zones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<BarZone>,
    /// Orientation.
    #[serde(default)]
    pub orientation: Orientation,
    /// Colour rules for the whole tile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour_rules: Vec<ColourRule>,
}

impl BarTile {
    /// A horizontal bar over a fixed range.
    #[must_use]
    pub fn new(binding: Binding, min: f64, max: f64) -> Self {
        Self {
            label: None,
            binding,
            min: BarLimit::Fixed(min),
            max: BarLimit::Fixed(max),
            zones: Vec::new(),
            orientation: Orientation::Horizontal,
            colour_rules: Vec::new(),
        }
    }

    /// The fill fraction `0.0..=1.0`, or `None` when the value or a limit is unavailable or
    /// the range is empty.
    pub fn fraction<S: ValueSource + ?Sized>(&self, source: &S) -> Option<f64> {
        let value = self.binding.resolve(source).as_f64()?;
        let min = self.min.resolve(source).as_f64()?;
        let max = self.max.resolve(source).as_f64()?;
        let span = max - min;
        (span.is_finite() && span > 0.0).then(|| ((value - min) / span).clamp(0.0, 1.0))
    }
}

/// Shift light rendering style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShiftLightStyle {
    /// A continuous RPM bar with zones.
    #[default]
    Bar,
    /// A row of discrete LEDs.
    Leds,
}

/// Shift points used by a shift-light tile.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShiftPoints {
    /// The car's shift points from the session YAML (`DriverCarSLFirstRPM`, ...).
    #[default]
    Car,
    /// User-defined RPM values.
    Custom {
        /// First light.
        first_rpm: f64,
        /// Shift now.
        shift_rpm: f64,
        /// All lights.
        last_rpm: f64,
        /// Blink.
        blink_rpm: f64,
    },
}

/// LED row or RPM bar with zones and blink.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ShiftLightsTile {
    /// Bar or LEDs.
    pub style: ShiftLightStyle,
    /// RPM source; defaults to the SDK `RPM` variable.
    pub rpm: Binding,
    /// Shift points; defaults to the car's.
    pub shift_points: ShiftPoints,
    /// Number of LEDs in [`ShiftLightStyle::Leds`] style.
    pub led_count: u8,
}

impl Default for ShiftLightsTile {
    fn default() -> Self {
        Self {
            style: ShiftLightStyle::Bar,
            rpm: Binding::raw("RPM"),
            shift_points: ShiftPoints::Car,
            led_count: 10,
        }
    }
}

/// One series of a trace tile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct TraceSeries {
    /// Legend label.
    pub label: String,
    /// Value to plot.
    pub binding: Binding,
    /// Line colour.
    pub colour: Colour,
    /// Value at the bottom of the plot.
    #[serde(default)]
    pub min: f64,
    /// Value at the top of the plot.
    #[serde(default = "one")]
    pub max: f64,
}

fn one() -> f64 {
    1.0
}

impl TraceSeries {
    /// A series over `0.0..=1.0`.
    #[must_use]
    pub fn new(label: impl Into<String>, binding: Binding, colour: impl Into<Colour>) -> Self {
        Self {
            label: label.into(),
            binding,
            colour: colour.into(),
            min: 0.0,
            max: 1.0,
        }
    }
}

/// Sparkline or multi-series trace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct TraceTile {
    /// Series, drawn in order.
    pub series: Vec<TraceSeries>,
    /// History length in seconds.
    pub window_seconds: f64,
}

impl Default for TraceTile {
    /// Throttle and brake pedal trace over 5 seconds.
    fn default() -> Self {
        Self {
            series: vec![
                TraceSeries::new("Throttle", Binding::raw("Throttle"), ColourRole::Positive),
                TraceSeries::new("Brake", Binding::raw("Brake"), ColourRole::Negative),
            ],
            window_seconds: 5.0,
        }
    }
}

/// Centred +/- bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DeltaBarTile {
    /// The delta to show; defaults to `LapDeltaToBestLap`.
    pub binding: Binding,
    /// Full scale in each direction, in the binding's unit (seconds by default).
    pub range: f64,
}

impl Default for DeltaBarTile {
    fn default() -> Self {
        Self {
            binding: Binding::raw("LapDeltaToBestLap"),
            range: 2.0,
        }
    }
}

/// Text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    /// Left.
    Left,
    /// Centre.
    #[default]
    Centre,
    /// Right.
    Right,
}

/// Static label.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct TextTile {
    /// Text.
    pub text: String,
    /// Alignment.
    pub alignment: Alignment,
}

impl TextTile {
    /// A centred label.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            alignment: Alignment::Centre,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn bar_fraction_uses_bound_limits() {
        let mut bar = BarTile::new(Binding::raw("RPM"), 0.0, 1.0);
        bar.max = BarLimit::Binding(Binding::derived("redline_rpm"));
        let source = HashMap::from([
            ("RPM".to_owned(), 6000.0),
            ("redline_rpm".to_owned(), 8000.0),
        ]);
        assert_eq!(bar.fraction(&source), Some(0.75));
    }

    #[test]
    fn bar_fraction_is_none_for_empty_range() {
        let bar = BarTile::new(Binding::raw("RPM"), 5.0, 5.0);
        let source = HashMap::from([("RPM".to_owned(), 6000.0)]);
        assert_eq!(bar.fraction(&source), None);
    }

    #[test]
    fn value_tile_output_combines_value_text_and_style() {
        let tile = ValueTile::new("TC", Binding::raw("dcTractionControl"))
            .with_format(ValueFormat::integer())
            .with_rule(
                ColourRule::new("dcTractionControl > 0").with_background(ColourRole::Negative),
            );
        let compiled = tile.compile();
        let output = compiled.evaluate(&HashMap::from([("dcTractionControl".to_owned(), 3.0)]));
        assert_eq!(output.text, "3");
        assert_eq!(
            output.style.background,
            Some(Colour::Role(ColourRole::Negative))
        );
    }

    #[test]
    fn value_tile_for_unpublished_variable_shows_dashes() {
        let tile = ValueTile::new("TC2", Binding::raw("dcTractionControl2"));
        let output = tile.compile().evaluate(&crate::NoValues);
        assert_eq!(output.text, "--");
        assert!(output.value.is_unavailable());
    }

    #[test]
    fn default_update_rates_follow_prd() {
        assert_eq!(
            Tile::Value(ValueTile::new("x", Binding::raw("x"))).default_update_hz(),
            Some(10)
        );
        assert_eq!(
            Tile::Gear(GearTile::default()).default_update_hz(),
            Some(60)
        );
        assert_eq!(Tile::Spacer.default_update_hz(), None);
    }
}
