//! DDU definitions: the grid, its cells and the default preset (W7).

use std::collections::{BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::binding::Binding;
use crate::colour::{ColourRole, ColourRule};
use crate::expr::ParseError;
use crate::format::ValueFormat;
use crate::tile::{
    BindingSlot, GearTile, MAX_TILE_HZ, ShiftLightsTile, Tile, TraceTile, ValueTile,
};

/// Largest accepted grid, per axis.
pub const MAX_GRID_SIZE: u16 = 32;
/// Largest accepted number of cells.
pub const MAX_CELLS: usize = 256;

/// Which cars a DDU applies to. A car-specific DDU wins over an all-cars one with the same
/// name (see [`select_for_car`]).
///
/// Serialised as `"all_cars"` or `{ car = "<car path>" }`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DduScope {
    /// Every car.
    #[default]
    AllCars,
    /// One car, by its SDK `CarPath` (e.g. `mx5 mx52016`).
    Car(String),
}

/// One cell of the grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DduCell {
    /// Stable id, unique within the definition (used by the editor and undo history).
    pub id: String,
    /// Zero-based row.
    pub row: u16,
    /// Zero-based column.
    pub column: u16,
    /// Rows covered (at least 1).
    #[serde(default = "one")]
    pub row_span: u16,
    /// Columns covered (at least 1).
    #[serde(default = "one")]
    pub column_span: u16,
    /// Update rate override in Hz; `None` uses [`Tile::default_update_hz`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_hz: Option<u32>,
    /// The tile.
    pub tile: Tile,
}

fn one() -> u16 {
    1
}

impl DduCell {
    /// A 1×1 cell.
    #[must_use]
    pub fn new(id: impl Into<String>, row: u16, column: u16, tile: Tile) -> Self {
        Self {
            id: id.into(),
            row,
            column,
            row_span: 1,
            column_span: 1,
            update_hz: None,
            tile,
        }
    }

    /// Sets the span.
    #[must_use]
    pub fn with_span(mut self, row_span: u16, column_span: u16) -> Self {
        self.row_span = row_span;
        self.column_span = column_span;
        self
    }

    /// Sets the update rate override.
    #[must_use]
    pub fn with_update_hz(mut self, hz: u32) -> Self {
        self.update_hz = Some(hz);
        self
    }

    /// The effective update rate clamped to `1..=MAX_TILE_HZ`, or `None` for static tiles
    /// without an override.
    #[must_use]
    pub fn effective_update_hz(&self) -> Option<u32> {
        self.update_hz
            .or_else(|| self.tile.default_update_hz())
            .map(|hz| hz.clamp(1, MAX_TILE_HZ))
    }

    fn row_end(&self) -> u32 {
        u32::from(self.row) + u32::from(self.row_span)
    }

    fn column_end(&self) -> u32 {
        u32::from(self.column) + u32::from(self.column_span)
    }

    fn overlaps(&self, other: &Self) -> bool {
        u32::from(self.row) < other.row_end()
            && u32::from(other.row) < self.row_end()
            && u32::from(self.column) < other.column_end()
            && u32::from(other.column) < self.column_end()
    }
}

/// A grid problem found by [`DduDefinition::grid_issues`]. Cells with issues are still
/// stored; the editor shows the issue and the renderer skips cells that do not fit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GridIssue {
    /// Rows or columns are zero or above [`MAX_GRID_SIZE`].
    #[error("grid size {rows}x{columns} is outside 1..={max}")]
    BadGridSize {
        /// Rows.
        rows: u16,
        /// Columns.
        columns: u16,
        /// Limit.
        max: u16,
    },
    /// More than [`MAX_CELLS`] cells.
    #[error("more than {max} cells")]
    TooManyCells {
        /// Limit.
        max: usize,
    },
    /// A cell id is empty.
    #[error("a cell has an empty id")]
    EmptyId,
    /// Two cells share an id.
    #[error("duplicate cell id '{0}'")]
    DuplicateId(String),
    /// A span is zero.
    #[error("cell '{0}' has a zero span")]
    ZeroSpan(String),
    /// A cell extends past the grid.
    #[error("cell '{0}' does not fit in the grid")]
    OutOfBounds(String),
    /// Two cells cover the same grid slot.
    #[error("cells '{0}' and '{1}' overlap")]
    Overlap(String, String),
}

/// An invalid expression in a cell, for the editor to flag.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("cell '{cell_id}': {location:?}: {error}")]
#[non_exhaustive]
pub struct Diagnostic {
    /// The cell.
    pub cell_id: String,
    /// Which binding or rule.
    pub location: DiagnosticLocation,
    /// The parse error, with its byte position in that expression.
    pub error: ParseError,
}

/// Where a [`Diagnostic`] points inside a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticLocation {
    /// A binding.
    Binding(BindingSlot),
    /// A colour rule condition, by index.
    ColourRule(usize),
}

/// A DDU: a grid of tiles (PRD "DDU composer").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DduDefinition {
    /// Name shown in the editor; also the key for car-specific overrides.
    pub name: String,
    /// Grid rows.
    pub rows: u16,
    /// Grid columns.
    pub columns: u16,
    /// All cars or one car.
    #[serde(default)]
    pub scope: DduScope,
    /// Cells.
    #[serde(default)]
    pub cells: Vec<DduCell>,
}

impl Default for DduDefinition {
    fn default() -> Self {
        Self::new("DDU", 4, 6)
    }
}

impl DduDefinition {
    /// An empty grid.
    #[must_use]
    pub fn new(name: impl Into<String>, rows: u16, columns: u16) -> Self {
        Self {
            name: name.into(),
            rows,
            columns,
            scope: DduScope::AllCars,
            cells: Vec::new(),
        }
    }

    /// Sets the scope.
    #[must_use]
    pub fn with_scope(mut self, scope: DduScope) -> Self {
        self.scope = scope;
        self
    }

    /// Appends a cell.
    #[must_use]
    pub fn with_cell(mut self, cell: DduCell) -> Self {
        self.cells.push(cell);
        self
    }

    /// The cell with `id`.
    #[must_use]
    pub fn cell(&self, id: &str) -> Option<&DduCell> {
        self.cells.iter().find(|cell| cell.id == id)
    }

    /// A new id `<prefix>-<n>` not used by any cell, with the smallest `n >= 1`.
    #[must_use]
    pub fn fresh_cell_id(&self, prefix: &str) -> String {
        let used: HashSet<&str> = self.cells.iter().map(|cell| cell.id.as_str()).collect();
        (1..)
            .map(|n: u64| format!("{prefix}-{n}"))
            .find(|id| !used.contains(id.as_str()))
            .unwrap_or_else(|| prefix.to_owned())
    }

    /// Checks the grid: size, ids, spans, bounds and overlaps.
    #[must_use]
    pub fn grid_issues(&self) -> Vec<GridIssue> {
        let mut issues = Vec::new();
        if !(1..=MAX_GRID_SIZE).contains(&self.rows) || !(1..=MAX_GRID_SIZE).contains(&self.columns)
        {
            issues.push(GridIssue::BadGridSize {
                rows: self.rows,
                columns: self.columns,
                max: MAX_GRID_SIZE,
            });
        }
        if self.cells.len() > MAX_CELLS {
            issues.push(GridIssue::TooManyCells { max: MAX_CELLS });
            return issues;
        }
        let mut seen = HashSet::new();
        for cell in &self.cells {
            if cell.id.is_empty() {
                issues.push(GridIssue::EmptyId);
            } else if !seen.insert(cell.id.as_str()) {
                issues.push(GridIssue::DuplicateId(cell.id.clone()));
            }
            if cell.row_span == 0 || cell.column_span == 0 {
                issues.push(GridIssue::ZeroSpan(cell.id.clone()));
            } else if cell.row_end() > u32::from(self.rows)
                || cell.column_end() > u32::from(self.columns)
            {
                issues.push(GridIssue::OutOfBounds(cell.id.clone()));
            }
        }
        for (i, a) in self.cells.iter().enumerate() {
            for b in self.cells.iter().skip(i + 1) {
                if a.overlaps(b) {
                    issues.push(GridIssue::Overlap(a.id.clone(), b.id.clone()));
                }
            }
        }
        issues
    }

    /// Every invalid binding and colour rule, for the editor to flag.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        for cell in &self.cells {
            for (slot, binding) in cell.tile.bindings() {
                if let Err(error) = binding.validate() {
                    out.push(Diagnostic {
                        cell_id: cell.id.clone(),
                        location: DiagnosticLocation::Binding(slot),
                        error,
                    });
                }
            }
            for rule_error in
                crate::colour::CompiledRules::compile(cell.tile.colour_rules()).errors()
            {
                out.push(Diagnostic {
                    cell_id: cell.id.clone(),
                    location: DiagnosticLocation::ColourRule(rule_error.index),
                    error: rule_error.error.clone(),
                });
            }
        }
        out
    }

    /// Every identifier any tile or rule reads, sorted. The UI checks these against the
    /// variables the current car publishes.
    #[must_use]
    pub fn identifiers(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for cell in &self.cells {
            for (_, binding) in cell.tile.bindings() {
                out.extend(binding.identifiers());
            }
            for rule in cell.tile.colour_rules() {
                if let Ok(expr) = crate::expr::Expr::parse(&rule.condition) {
                    out.extend(expr.identifiers().iter().cloned());
                }
            }
        }
        out
    }

    /// The default preset reproducing the reference DDU (W7).
    ///
    /// A 4×14 grid:
    ///
    /// ```text
    /// row 0  | input trace (throttle, brake)                               |
    /// row 1  | speed  | RPM bar with shift lights                          |
    /// row 2  | Fuel/Lap | Fuel     |  GEAR  | Laps Left | Fuel Left        |
    /// row 3  | MAP | TC2 | TC      |  GEAR  | ABS | BB  | CS               |
    /// ```
    #[must_use]
    pub fn reference_default() -> Self {
        let value = |id: &str, row, column, span, tile: ValueTile| {
            DduCell::new(id, row, column, Tile::Value(tile)).with_span(1, span)
        };
        let setting = |label: &str, var: &str| {
            ValueTile::new(label, Binding::raw(var)).with_format(ValueFormat::integer())
        };
        Self::new("Reference DDU", 4, 14)
            .with_cell(
                DduCell::new("trace", 0, 0, Tile::Trace(TraceTile::default())).with_span(1, 14),
            )
            .with_cell(value(
                "speed",
                1,
                0,
                2,
                ValueTile::new("Speed", Binding::expression("Speed * 3.6"))
                    .with_format(ValueFormat::integer())
                    .with_unit("km/h"),
            ))
            .with_cell(
                DduCell::new("rpm", 1, 2, Tile::ShiftLights(ShiftLightsTile::default()))
                    .with_span(1, 12),
            )
            .with_cell(value(
                "fuel-per-lap",
                2,
                0,
                3,
                ValueTile::new("Fuel/Lap", Binding::derived("fuel_per_lap"))
                    .with_format(ValueFormat::number(2))
                    .with_unit("L"),
            ))
            .with_cell(value(
                "fuel",
                2,
                3,
                3,
                ValueTile::new("Fuel", Binding::raw("FuelLevel"))
                    .with_format(ValueFormat::number(1))
                    .with_unit("L"),
            ))
            .with_cell(DduCell::new("gear", 2, 6, Tile::Gear(GearTile::default())).with_span(2, 2))
            .with_cell(value(
                "laps-left",
                2,
                8,
                3,
                ValueTile::new("Laps Left", Binding::derived("laps_of_fuel"))
                    .with_format(ValueFormat::number(1))
                    .with_rule(
                        ColourRule::new("laps_of_fuel < 2")
                            .with_background(ColourRole::Warning)
                            .flashing(),
                    ),
            ))
            .with_cell(value(
                "fuel-left",
                2,
                11,
                3,
                ValueTile::new("Fuel Left", Binding::derived("time_of_fuel"))
                    .with_format(ValueFormat::duration()),
            ))
            .with_cell(value("map", 3, 0, 2, setting("MAP", "dcFuelMixture")))
            .with_cell(value("tc2", 3, 2, 2, setting("TC2", "dcTractionControl2")))
            .with_cell(value(
                "tc",
                3,
                4,
                2,
                setting("TC", "dcTractionControl").with_rule(
                    ColourRule::new("dcTractionControl > 0").with_background(ColourRole::Negative),
                ),
            ))
            .with_cell(value("abs", 3, 8, 2, setting("ABS", "dcABS")))
            .with_cell(value(
                "bb",
                3,
                10,
                2,
                ValueTile::new("BB", Binding::raw("dcBrakeBias"))
                    .with_format(ValueFormat::number(1)),
            ))
            .with_cell(value("cs", 3, 12, 2, setting("CS", "dcThrottleShape")))
    }
}

/// Picks the DDU named `name` for the current car: a [`DduScope::Car`] definition matching
/// `car_path` (case-insensitive) wins over a [`DduScope::AllCars`] one.
#[must_use]
pub fn select_for_car<'a>(
    definitions: &'a [DduDefinition],
    name: &str,
    car_path: Option<&str>,
) -> Option<&'a DduDefinition> {
    let named = || definitions.iter().filter(move |def| def.name == name);
    car_path
        .and_then(|car| {
            named().find(
                |def| matches!(&def.scope, DduScope::Car(path) if path.eq_ignore_ascii_case(car)),
            )
        })
        .or_else(|| named().find(|def| def.scope == DduScope::AllCars))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Colour, NoValues};
    use std::collections::HashMap;

    #[test]
    fn reference_default_has_a_valid_grid() {
        assert_eq!(DduDefinition::reference_default().grid_issues(), Vec::new());
    }

    #[test]
    fn reference_default_has_no_diagnostics() {
        assert_eq!(DduDefinition::reference_default().diagnostics(), Vec::new());
    }

    #[test]
    fn reference_default_lists_identifiers() {
        let ids = DduDefinition::reference_default().identifiers();
        for name in [
            "Speed",
            "RPM",
            "Gear",
            "FuelLevel",
            "fuel_per_lap",
            "laps_of_fuel",
            "time_of_fuel",
            "dcFuelMixture",
            "dcTractionControl",
            "dcTractionControl2",
            "dcABS",
            "dcBrakeBias",
            "dcThrottleShape",
            "Throttle",
            "Brake",
        ] {
            assert!(ids.contains(name), "{name}");
        }
    }

    #[test]
    fn reference_tc_tile_turns_red_when_tc_is_on() {
        let ddu = DduDefinition::reference_default();
        let Some(Tile::Value(tc)) = ddu.cell("tc").map(|c| &c.tile) else {
            panic!("tc tile missing");
        };
        let output = tc
            .compile()
            .evaluate(&HashMap::from([("dcTractionControl".to_owned(), 2.0)]));
        assert_eq!(
            output.style.background,
            Some(Colour::Role(ColourRole::Negative))
        );
    }

    #[test]
    fn reference_tiles_show_dashes_when_car_publishes_nothing() {
        let ddu = DduDefinition::reference_default();
        for cell in &ddu.cells {
            if let Tile::Value(tile) = &cell.tile {
                assert_eq!(tile.compile().evaluate(&NoValues).text, "--", "{}", cell.id);
            }
        }
    }

    #[test]
    fn grid_issues_detect_overlap_bounds_and_duplicates() {
        let ddu = DduDefinition::new("t", 2, 2)
            .with_cell(DduCell::new("a", 0, 0, Tile::Spacer).with_span(2, 1))
            .with_cell(DduCell::new("b", 1, 0, Tile::Spacer))
            .with_cell(DduCell::new("c", 1, 1, Tile::Spacer).with_span(1, 2))
            .with_cell(DduCell::new("a", 0, 1, Tile::Spacer))
            .with_cell(DduCell::new("z", 0, 1, Tile::Spacer).with_span(0, 1));
        let issues = ddu.grid_issues();
        assert!(issues.contains(&GridIssue::Overlap("a".into(), "b".into())));
        assert!(issues.contains(&GridIssue::OutOfBounds("c".into())));
        assert!(issues.contains(&GridIssue::DuplicateId("a".into())));
        assert!(issues.contains(&GridIssue::ZeroSpan("z".into())));
    }

    #[test]
    fn diagnostics_flag_invalid_expressions_and_rules() {
        let ddu = DduDefinition::new("t", 1, 2)
            .with_cell(DduCell::new(
                "a",
                0,
                0,
                Tile::Value(ValueTile::new("A", Binding::expression("1 +"))),
            ))
            .with_cell(DduCell::new(
                "b",
                0,
                1,
                Tile::Value(
                    ValueTile::new("B", Binding::raw("x"))
                        .with_rule(ColourRule::new("x >> 1"))
                        .with_rule(ColourRule::new("x > 1")),
                ),
            ));
        let diagnostics = ddu.diagnostics();
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].cell_id, "a");
        assert_eq!(
            diagnostics[0].location,
            DiagnosticLocation::Binding(BindingSlot::Main)
        );
        assert_eq!(diagnostics[1].location, DiagnosticLocation::ColourRule(0));
    }

    #[test]
    fn fresh_cell_id_skips_used_ids() {
        let ddu = DduDefinition::new("t", 1, 3)
            .with_cell(DduCell::new("value-1", 0, 0, Tile::Spacer))
            .with_cell(DduCell::new("value-3", 0, 1, Tile::Spacer));
        assert_eq!(ddu.fresh_cell_id("value"), "value-2");
    }

    #[test]
    fn effective_update_hz_uses_override_then_default() {
        let cell = DduCell::new(
            "t",
            0,
            0,
            Tile::Value(ValueTile::new("x", Binding::raw("x"))),
        );
        assert_eq!(cell.effective_update_hz(), Some(10));
        assert_eq!(
            cell.clone().with_update_hz(500).effective_update_hz(),
            Some(60)
        );
        assert_eq!(
            DduCell::new("s", 0, 0, Tile::Spacer).effective_update_hz(),
            None
        );
    }

    #[test]
    fn car_specific_definition_wins() {
        let defs = vec![
            DduDefinition::new("Main", 1, 1),
            DduDefinition::new("Main", 2, 2).with_scope(DduScope::Car("mx5 mx52016".into())),
            DduDefinition::new("Other", 3, 3),
        ];
        assert_eq!(
            select_for_car(&defs, "Main", Some("MX5 MX52016")).map(|d| d.rows),
            Some(2)
        );
        assert_eq!(
            select_for_car(&defs, "Main", Some("dallarap217")).map(|d| d.rows),
            Some(1)
        );
        assert_eq!(select_for_car(&defs, "Main", None).map(|d| d.rows), Some(1));
        assert!(select_for_car(&defs, "Missing", None).is_none());
    }
}
