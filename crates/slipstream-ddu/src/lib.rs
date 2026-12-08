//! DDU composer: tile grid, bindings, colour rules and the sandboxed expression evaluator.
//!
//! This crate is the UI-free model of the DDU composer (PRD "DDU composer", W7). It defines
//! what a dashboard is ([`DduDefinition`]: a grid of [`DduCell`]s, each holding a [`Tile`]),
//! how tiles read data ([`Binding`] resolved through a [`ValueSource`]), how they format it
//! ([`ValueFormat`]) and how they are coloured ([`ColourRule`]). Rendering lives in
//! `slipstream-widgets`.
//!
//! Expressions are parsed by a small in-house parser (see [`expr`] for the grammar and
//! limits) so the sandbox is easy to audit (NFR-22). Nothing in this crate panics on bad
//! input: invalid expressions become [`TileValue::Invalid`] and missing data becomes
//! [`TileValue::Missing`], which renders as `--` with a dimmed border.
//!
//! ```
//! use slipstream_ddu::{Binding, TileValue, ValueFormat, format_tile_value};
//! use std::collections::HashMap;
//!
//! let source = HashMap::from([("FuelLevel".to_owned(), 30.0), ("fuel_per_lap".to_owned(), 2.4)]);
//! let laps = Binding::expression("FuelLevel / fuel_per_lap").compile();
//! let value = laps.resolve(&source);
//! assert_eq!(format_tile_value(&value, &ValueFormat::number(1)), "12.5");
//! assert_eq!(Binding::raw("dcABS").resolve(&source), TileValue::Missing);
//! ```

mod binding;
mod colour;
mod definition;
pub mod expr;
mod format;
mod tile;

pub use binding::{Binding, CompiledBinding, TileValue};
pub use colour::{
    Colour, ColourParseError, ColourRole, ColourRule, CompiledRules, RuleError, TileStyle,
    evaluate_rules,
};
pub use definition::{
    DduCell, DduDefinition, DduScope, Diagnostic, DiagnosticLocation, GridIssue, MAX_CELLS,
    MAX_GRID_SIZE, select_for_car,
};
pub use expr::{Expr, FnSource, NoValues, ParseError, ParseErrorKind, ValueSource};
pub use format::{
    FormatKind, MAX_DECIMALS, MISSING, ValueFormat, format, format_gear, format_tile_value,
};
pub use tile::{
    Alignment, BarLimit, BarTile, BarZone, BindingSlot, CompiledValueTile, DELTA_TILE_HZ,
    DeltaBarTile, FAST_TILE_HZ, GearTile, MAX_TILE_HZ, Orientation, ShiftLightStyle,
    ShiftLightsTile, ShiftPoints, TextTile, Tile, TraceSeries, TraceTile, VALUE_TILE_HZ, ValueTile,
    ValueTileOutput,
};
