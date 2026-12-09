//! W7 DDU dashboard: renders a [`DduDefinition`] grid of tiles bound to
//! telemetry, derived metrics or sandboxed expressions.
//!
//! Definitions come from the profile through a [`DduLibrary`], compiled once
//! per profile load. Each cell keeps its own update rate (value tiles 10 Hz,
//! gear and RPM 60 Hz) through a small render cache in the library: the cell's
//! last output and, for trace tiles bound to something other than the pedal
//! history, a ring buffer of samples. Tiles bound to a value the car does not
//! publish show `--` with a dimmed border; an invalid expression shows `ERR`
//! and never crashes rendering.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use gpui_kit::InteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, Window,
    div, px, relative, rems,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_ddu::{
    Alignment, CompiledBinding, CompiledRules, CompiledValueTile, DduCell, DduDefinition, DduScope,
    Orientation, ShiftLightStyle, ShiftPoints, Tile, TileStyle, TileValue, ValueSource,
    format_gear, format_tile_value,
};
use slipstream_model::RaceSnapshot;
use slipstream_model::format::{Units, convert_labelled};

use crate::palette::HudPalette;
use crate::parts::canvas;
use crate::parts::{caption, figure, panel};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};
use crate::widgets::input_trace::line;

/// Reads snapshot values for DDU bindings: derived metrics first, then raw
/// SDK variables, plus a few car constants from the session YAML.
pub struct SnapshotSource<'a>(pub &'a RaceSnapshot);

impl ValueSource for SnapshotSource<'_> {
    fn value(&self, ident: &str) -> Option<f64> {
        let shift = &self.0.car.shift_points;
        let known = |v: f32| (v > 0.0).then_some(f64::from(v));
        match ident {
            "redline_rpm" => known(shift.redline),
            "shift_rpm" => known(shift.shift),
            "first_shift_rpm" => known(shift.first),
            "last_shift_rpm" => known(shift.last),
            "tank_capacity" => self.0.fuel.tank_capacity.map(f64::from),
            _ => self.0.metric(ident),
        }
    }
}

/// DDU widget settings (W7).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DduSettings {
    /// Name of the DDU definition in the profile. A car-specific definition
    /// with this name wins over the all-cars one; with no match the
    /// reference DDU is shown.
    pub definition: String,
}

impl Default for DduSettings {
    fn default() -> Self {
        Self {
            definition: "Reference DDU".into(),
        }
    }
}

impl WidgetSettings for DduSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] =
            &[
                SettingField::new("definition", "Dashboard", FieldKind::Text)
                    .with_help("Edit dashboards in the DDU composer."),
            ];
        FIELDS
    }
}

/// A compiled cell plus its render cache.
#[derive(Debug)]
struct CompiledCell {
    cell: DduCell,
    value: Option<CompiledValueTile>,
    binding: Option<CompiledBinding>,
    rules: CompiledRules,
    cache: Mutex<CellCache>,
}

#[derive(Debug, Default)]
struct CellCache {
    /// Update tick (session time × rate) of `output`.
    tick: Option<i64>,
    output: Option<CellView>,
    /// Trace samples `(session_time, values per series)`.
    trace: VecDeque<(f64, Vec<Option<f64>>)>,
}

/// A compiled definition.
#[derive(Debug)]
struct CompiledDdu {
    definition: DduDefinition,
    cells: Vec<CompiledCell>,
}

impl CompiledDdu {
    fn new(definition: DduDefinition) -> Self {
        let cells = definition
            .cells
            .iter()
            .map(|cell| {
                let (value, binding) = match &cell.tile {
                    Tile::Value(tile) => (Some(tile.compile()), None),
                    Tile::Gear(tile) => (None, Some(tile.binding.compile())),
                    Tile::Bar(tile) => (None, Some(tile.binding.compile())),
                    Tile::ShiftLights(tile) => (None, Some(tile.rpm.compile())),
                    Tile::DeltaBar(tile) => (None, Some(tile.binding.compile())),
                    _ => (None, None),
                };
                CompiledCell {
                    rules: CompiledRules::compile(cell.tile.colour_rules()),
                    cell: cell.clone(),
                    value,
                    binding,
                    cache: Mutex::new(CellCache::default()),
                }
            })
            .collect();
        Self { definition, cells }
    }
}

/// The profile's DDU definitions, compiled once (PRD "DDU composer").
#[derive(Debug)]
pub struct DduLibrary {
    compiled: Vec<CompiledDdu>,
    reference: CompiledDdu,
}

impl Default for DduLibrary {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl DduLibrary {
    /// Compiles `definitions`. The reference DDU is always available.
    #[must_use]
    pub fn new(definitions: Vec<DduDefinition>) -> Self {
        Self {
            compiled: definitions.into_iter().map(CompiledDdu::new).collect(),
            reference: CompiledDdu::new(DduDefinition::reference_default()),
        }
    }

    /// Parses the profile's opaque DDU tables; unreadable ones are skipped
    /// and their count returned.
    #[must_use]
    pub fn from_tables(tables: &[toml::Table]) -> (Self, usize) {
        let mut skipped = 0;
        let definitions = tables
            .iter()
            .filter_map(|table| {
                let parsed = toml::Value::Table(table.clone())
                    .try_into::<DduDefinition>()
                    .ok();
                if parsed.is_none() {
                    skipped += 1;
                }
                parsed
            })
            .collect();
        (Self::new(definitions), skipped)
    }

    /// Definitions, for the composer.
    pub fn definitions(&self) -> impl Iterator<Item = &DduDefinition> {
        self.compiled.iter().map(|c| &c.definition)
    }

    /// The definition named `name` for the current car: a car-specific one
    /// wins over the all-cars one (same rule as
    /// [`slipstream_ddu::select_for_car`]); the reference DDU otherwise.
    fn select(&self, name: &str, car_path: Option<&str>) -> &CompiledDdu {
        let named = || self.compiled.iter().filter(|c| c.definition.name == name);
        car_path
            .and_then(|car| {
                named().find(|c| {
                    matches!(&c.definition.scope, DduScope::Car(path) if path.eq_ignore_ascii_case(car))
                })
            })
            .or_else(|| named().find(|c| c.definition.scope == DduScope::AllCars))
            .unwrap_or(&self.reference)
    }
}

/// Normalised `(x, y)` points of a trace, both 0..1.
pub type Points = Arc<Vec<(f32, f32)>>;

/// One trace series: its colour and points.
pub type TraceLine = (slipstream_ddu::Colour, Points);

/// What one cell shows.
#[derive(Debug, Clone, PartialEq)]
pub enum CellView {
    Value {
        label: SharedString,
        text: SharedString,
        unit: SharedString,
        unavailable: bool,
        invalid: bool,
        style: TileStyle,
    },
    Gear {
        text: SharedString,
        colour: GearColour,
        unavailable: bool,
        style: TileStyle,
    },
    Bar {
        label: SharedString,
        fraction: Option<f32>,
        colour: Option<slipstream_ddu::Colour>,
        vertical: bool,
        style: TileStyle,
    },
    Shift {
        fill: f32,
        leds: Option<u8>,
        state: ShiftLevel,
    },
    Trace {
        series: Vec<TraceLine>,
    },
    Delta {
        text: SharedString,
        value: Option<f32>,
        fraction: f32,
    },
    Text {
        text: SharedString,
        alignment: Alignment,
    },
    Spacer,
}

/// Gear glyph colour by shift state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GearColour {
    Normal,
    Shift,
    Blink,
}

/// Shift light level for a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShiftLevel {
    Off,
    Building,
    Shift,
    BlinkOn,
    BlinkOff,
}

/// One cell with its grid placement.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedCell {
    pub id: SharedString,
    pub row: u16,
    pub column: u16,
    pub row_span: u16,
    pub column_span: u16,
    pub view: CellView,
    /// Flash phase for rules that blink.
    pub flash_on: bool,
}

/// What the DDU shows.
#[derive(Debug, Clone, PartialEq)]
pub struct DduView {
    pub rows: u16,
    pub columns: u16,
    pub cells: Vec<PlacedCell>,
}

const FLASH_HZ: f64 = 2.0;
const BLINK_HZ: f64 = 8.0;

fn lock(cache: &Mutex<CellCache>) -> MutexGuard<'_, CellCache> {
    cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn as_f32(value: &TileValue) -> Option<f32> {
    value.as_f64().map(|v| v as f32)
}

fn evaluate(
    compiled: &CompiledCell,
    snapshot: &RaceSnapshot,
    units: Units,
    cache: &mut CellCache,
) -> CellView {
    let source = SnapshotSource(snapshot);
    let style = compiled.rules.evaluate(&source);
    let resolve = || {
        compiled
            .binding
            .as_ref()
            .map_or(TileValue::Missing, |b| b.resolve(&source))
    };
    match &compiled.cell.tile {
        Tile::Value(tile) => {
            let output = compiled.value.as_ref().map(|v| v.evaluate(&source));
            match output {
                Some(output) => {
                    // PLAT-25: a value labelled with a metric unit follows the
                    // user's units. Colour rules still see the raw SDK value.
                    let unit = tile.unit.clone().unwrap_or_default();
                    let converted = output
                        .value
                        .as_f64()
                        .and_then(|v| convert_labelled(units, v, &unit));
                    let (text, unit) = match converted {
                        Some((value, label)) => (
                            format_tile_value(&TileValue::Value(value), &tile.format),
                            label.to_owned(),
                        ),
                        None => (output.text, unit),
                    };
                    CellView::Value {
                        label: tile.label.clone().into(),
                        unavailable: output.value.is_unavailable(),
                        invalid: matches!(output.value, TileValue::Invalid(_)),
                        text: if matches!(output.value, TileValue::Invalid(_)) {
                            "ERR".into()
                        } else {
                            text.into()
                        },
                        unit: unit.into(),
                        style: output.style,
                    }
                }
                None => CellView::Spacer,
            }
        }
        Tile::Gear(tile) => {
            let value = resolve();
            let car = &snapshot.car;
            CellView::Gear {
                text: value
                    .as_f64()
                    .map_or_else(|| slipstream_ddu::MISSING.to_owned(), format_gear)
                    .into(),
                colour: match car.shift_state {
                    slipstream_model::snapshot::ShiftState::Shift if tile.colour_by_shift_state => {
                        GearColour::Shift
                    }
                    slipstream_model::snapshot::ShiftState::Blink if tile.colour_by_shift_state => {
                        GearColour::Blink
                    }
                    _ => GearColour::Normal,
                },
                unavailable: value.is_unavailable(),
                style,
            }
        }
        Tile::Bar(tile) => {
            let fraction = tile.fraction(&source).map(|f| f as f32);
            let colour = fraction.and_then(|f| {
                tile.zones
                    .iter()
                    .find(|z| f64::from(f) >= z.from && f64::from(f) <= z.to)
                    .map(|z| z.colour)
            });
            CellView::Bar {
                label: tile.label.clone().unwrap_or_default().into(),
                fraction,
                colour,
                vertical: tile.orientation == Orientation::Vertical,
                style,
            }
        }
        Tile::ShiftLights(tile) => {
            let rpm = as_f32(&resolve());
            let car = &snapshot.car;
            let (first, shift, last, blink) = match tile.shift_points {
                ShiftPoints::Custom {
                    first_rpm,
                    shift_rpm,
                    last_rpm,
                    blink_rpm,
                } => (
                    first_rpm as f32,
                    shift_rpm as f32,
                    last_rpm as f32,
                    blink_rpm as f32,
                ),
                _ => {
                    let p = car.shift_points;
                    if p.is_known() {
                        (p.first, p.shift, p.last, p.blink)
                    } else {
                        let top = if p.redline > 0.0 { p.redline } else { 8000.0 };
                        (top * 0.6, top * 0.95, top, top * 1.02)
                    }
                }
            };
            let blink_on = (snapshot.session_time * BLINK_HZ * 2.0).floor() as i64 % 2 == 0;
            let (fill, state) = match rpm {
                None => (0.0, ShiftLevel::Off),
                Some(rpm) if blink > 0.0 && rpm >= blink => (
                    1.0,
                    if blink_on {
                        ShiftLevel::BlinkOn
                    } else {
                        ShiftLevel::BlinkOff
                    },
                ),
                Some(rpm) if rpm >= shift => (1.0, ShiftLevel::Shift),
                Some(rpm) if rpm >= first && last > first => (
                    ((rpm - first) / (last - first)).clamp(0.0, 1.0),
                    ShiftLevel::Building,
                ),
                Some(_) => (0.0, ShiftLevel::Off),
            };
            CellView::Shift {
                fill,
                leds: (tile.style == ShiftLightStyle::Leds).then_some(tile.led_count.max(1)),
                state,
            }
        }
        Tile::Trace(tile) => {
            let now = snapshot.session_time;
            let window = tile.window_seconds.clamp(1.0, 15.0);
            // Pedal bindings read the gap-free input history; anything else
            // is sampled into this cell's ring buffer.
            let values: Vec<Option<f64>> = tile
                .series
                .iter()
                .map(|s| s.binding.resolve(&source).as_f64())
                .collect();
            cache.trace.push_back((now, values));
            while cache
                .trace
                .front()
                .is_some_and(|(t, _)| *t < now - window || *t > now)
            {
                cache.trace.pop_front();
            }
            let series = tile
                .series
                .iter()
                .enumerate()
                .map(|(ix, s)| {
                    let span = (s.max - s.min).abs().max(f64::EPSILON);
                    let pedal = match &s.binding {
                        slipstream_ddu::Binding::Raw(name) => match name.as_str() {
                            "Throttle" => Some(0),
                            "Brake" => Some(1),
                            "Clutch" => Some(2),
                            _ => None,
                        },
                        _ => None,
                    };
                    let points: Vec<(f32, f32)> = match pedal {
                        Some(which) => snapshot
                            .inputs
                            .samples
                            .iter()
                            .filter(|p| p.session_time >= now - window)
                            .map(|p| {
                                let v = match which {
                                    0 => p.throttle,
                                    1 => p.brake,
                                    _ => p.clutch,
                                };
                                (
                                    ((p.session_time - (now - window)) / window) as f32,
                                    v.clamp(0.0, 1.0),
                                )
                            })
                            .collect(),
                        None => cache
                            .trace
                            .iter()
                            .filter_map(|(t, values)| {
                                let v = values.get(ix).copied().flatten()?;
                                Some((
                                    ((t - (now - window)) / window) as f32,
                                    (((v - s.min) / span) as f32).clamp(0.0, 1.0),
                                ))
                            })
                            .collect(),
                    };
                    (s.colour, Arc::new(points))
                })
                .collect();
            CellView::Trace { series }
        }
        Tile::DeltaBar(tile) => {
            let value = as_f32(&resolve());
            let range = tile.range.abs().max(0.01) as f32;
            CellView::Delta {
                text: slipstream_model::format::delta(value, 2).into(),
                value,
                fraction: value.map_or(0.0, |v| (v / range).clamp(-1.0, 1.0)),
            }
        }
        Tile::Text(tile) => CellView::Text {
            text: tile.text.clone().into(),
            alignment: tile.alignment,
        },
        _ => CellView::Spacer,
    }
}

/// W7.
pub struct Ddu;

impl Widget for Ddu {
    type Settings = DduSettings;
    type View = DduView;

    const KIND: WidgetKind = WidgetKind::Ddu;
    const DEFAULT_HZ: u32 = hz::REALTIME;

    fn present(snapshot: &RaceSnapshot, settings: &DduSettings, env: &PresentEnv) -> DduView {
        let car_path = snapshot.player_card().map(|card| card.car_path.as_str());
        let ddu = env.ddus.select(&settings.definition, car_path);
        let time = snapshot.session_time;
        let flash_on = (time * FLASH_HZ * 2.0).floor() as i64 % 2 == 0;
        let cells = ddu
            .cells
            .iter()
            .map(|compiled| {
                let cell = &compiled.cell;
                let rate = cell.effective_update_hz().unwrap_or(hz::SLOW).clamp(1, 60);
                let tick = (time * f64::from(rate)).floor() as i64;
                let mut cache = lock(&compiled.cache);
                let fresh = cache.tick != Some(tick) || cache.output.is_none();
                let view = if fresh {
                    let view = evaluate(compiled, snapshot, env.units, &mut cache);
                    cache.tick = Some(tick);
                    cache.output = Some(view.clone());
                    view
                } else {
                    cache.output.clone().unwrap_or(CellView::Spacer)
                };
                PlacedCell {
                    id: cell.id.clone().into(),
                    row: cell.row,
                    column: cell.column,
                    row_span: cell.row_span.max(1),
                    column_span: cell.column_span.max(1),
                    view,
                    flash_on,
                }
            })
            .collect();
        DduView {
            rows: ddu.definition.rows.max(1),
            columns: ddu.definition.columns.max(1),
            cells,
        }
    }

    fn render(
        view: &DduView,
        _: &DduSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        panel(palette)
            .p_1()
            .grid()
            .grid_cols(view.columns)
            .grid_rows(view.rows)
            .gap_1()
            .children(view.cells.iter().map(|cell| {
                div()
                    .id(SharedString::from(format!("ddu-{}", cell.id)))
                    .col_start(cell.column as i16 + 1)
                    .col_span(cell.column_span)
                    .row_start(cell.row as i16 + 1)
                    .row_span(cell.row_span)
                    .min_w_0()
                    .min_h_0()
                    .child(render_cell(cell, palette))
            }))
            .into_any_element()
    }
}

/// Background, border and text after colour rules, with the flash phase.
fn tile_frame(
    style: &TileStyle,
    unavailable: bool,
    flash_on: bool,
    palette: &HudPalette,
) -> (Hsla, Hsla, Hsla) {
    let lit = !style.flash || flash_on;
    let background = style
        .background
        .filter(|_| lit)
        .map_or(palette.surface_raised, |c| palette.ddu_colour(c));
    let border = if unavailable {
        palette.border_unavailable
    } else {
        style
            .border
            .filter(|_| lit)
            .map_or(palette.border, |c| palette.ddu_colour(c))
    };
    let text = style
        .text
        .map_or(palette.foreground, |c| palette.ddu_colour(c));
    (background, border, text)
}

fn tile_box(background: Hsla, border: Hsla) -> gpui_kit::Div {
    div()
        .size_full()
        .rounded(palette_radius_inner())
        .bg(background)
        .border_1()
        .border_color(border)
        .overflow_hidden()
}

/// Tiles sit inside the panel's padding, so their radius is the outer radius
/// minus that gap; a small fixed tier keeps them visibly rectangular.
fn palette_radius_inner() -> gpui_kit::Rems {
    rems(0.25)
}

fn render_cell(cell: &PlacedCell, palette: &HudPalette) -> AnyElement {
    match &cell.view {
        CellView::Value {
            label,
            text,
            unit,
            unavailable,
            invalid,
            style,
        } => {
            let (background, border, text_colour) =
                tile_frame(style, *unavailable, cell.flash_on, palette);
            tile_box(background, if *invalid { palette.slower } else { border })
                .flex()
                .flex_col()
                .justify_center()
                .px_2()
                .child(caption(label.clone(), palette))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap_1()
                        .child(
                            figure(text.clone())
                                .text_lg()
                                .font_weight(FontWeight::BOLD)
                                .text_color(if *unavailable {
                                    palette.muted_foreground
                                } else {
                                    text_colour
                                }),
                        )
                        .when(!unit.is_empty() && !*unavailable, |this| {
                            this.child(caption(unit.clone(), palette))
                        }),
                )
                .into_any_element()
        }
        CellView::Gear {
            text,
            colour,
            unavailable,
            style,
        } => {
            let (background, border, text_colour) =
                tile_frame(style, *unavailable, cell.flash_on, palette);
            let glyph = match colour {
                GearColour::Shift => palette.shift_now,
                GearColour::Blink => palette.shift_blink,
                GearColour::Normal => text_colour,
            };
            tile_box(background, border)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    figure(text.clone())
                        .text_size(rems(3.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(glyph),
                )
                .into_any_element()
        }
        CellView::Bar {
            label,
            fraction,
            colour,
            vertical,
            style,
        } => {
            let (background, border, _) =
                tile_frame(style, fraction.is_none(), cell.flash_on, palette);
            let fill = colour.map_or(palette.accent, |c| palette.ddu_colour(c));
            let amount = fraction.unwrap_or(0.0);
            let bar = div().absolute().bg(fill).rounded_sm();
            let bar = if *vertical {
                bar.left_0().right_0().bottom_0().h(relative(amount))
            } else {
                bar.top_0().bottom_0().left_0().w(relative(amount))
            };
            tile_box(background, border)
                .relative()
                .child(bar)
                .when(!label.is_empty(), |this| {
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_1()
                            .child(caption(label.clone(), palette)),
                    )
                })
                .into_any_element()
        }
        CellView::Shift { fill, leds, state } => {
            let colour_at = |at: f32| {
                if at < 0.6 {
                    palette.shift_early
                } else if at < 0.85 {
                    palette.shift_near
                } else {
                    palette.shift_now
                }
            };
            let lit = |at: f32| match state {
                ShiftLevel::Off | ShiftLevel::BlinkOff => None,
                ShiftLevel::BlinkOn => Some(palette.shift_blink),
                ShiftLevel::Shift => Some(palette.shift_now),
                ShiftLevel::Building => (at <= *fill).then(|| colour_at(at)),
            };
            let body = match leds {
                Some(count) => div()
                    .size_full()
                    .flex()
                    .gap_1()
                    .p_1()
                    .children((0..*count).map(|ix| {
                        let at = (f32::from(ix) + 0.5) / f32::from(*count);
                        div()
                            .flex_1()
                            .rounded_full()
                            .bg(lit(at).unwrap_or(palette.surface))
                    }))
                    .into_any_element(),
                None => {
                    let colour = lit(fill.min(0.999)).unwrap_or(palette.surface);
                    let width = match state {
                        ShiftLevel::Shift | ShiftLevel::BlinkOn => 1.0,
                        ShiftLevel::BlinkOff | ShiftLevel::Off => 0.0,
                        ShiftLevel::Building => *fill,
                    };
                    div()
                        .size_full()
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(relative(width))
                                .bg(colour),
                        )
                        .into_any_element()
                }
            };
            tile_box(palette.surface_raised, palette.border)
                .child(body)
                .into_any_element()
        }
        CellView::Trace { series } => {
            let lines: Vec<(Hsla, Points)> = series
                .iter()
                .map(|(colour, points)| (palette.ddu_colour(*colour), points.clone()))
                .collect();
            tile_box(palette.surface_raised, palette.border)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            for (colour, points) in &lines {
                                if let Some(path) = line(bounds, points, px(2.0)) {
                                    window.paint_path(path, *colour);
                                }
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element()
        }
        CellView::Delta {
            text,
            value,
            fraction,
        } => {
            let colour = crate::parts::delta_colour(*value, palette);
            tile_box(
                palette.surface_raised,
                if value.is_none() {
                    palette.border_unavailable
                } else {
                    palette.border
                },
            )
            .flex()
            .flex_col()
            .justify_center()
            .gap_1()
            .px_2()
            .child(
                figure(text.clone())
                    .font_weight(FontWeight::BOLD)
                    .text_color(colour),
            )
            .child(crate::widgets::lap_timer::delta_bar(
                *fraction, colour, palette,
            ))
            .into_any_element()
        }
        CellView::Text { text, alignment } => {
            let body = div()
                .size_full()
                .flex()
                .items_center()
                .px_2()
                .child(text.clone());
            match alignment {
                Alignment::Left => body.justify_start(),
                Alignment::Right => body.justify_end(),
                _ => body.justify_center(),
            }
            .into_any_element()
        }
        CellView::Spacer => div().into_any_element(),
    }
}

/// Scope helper for the composer: whether a definition is car-specific.
#[must_use]
pub fn is_car_specific(definition: &DduDefinition) -> bool {
    matches!(definition.scope, DduScope::Car(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::input::{VarCatalog, VarKind, VarMeta, VarTable};

    fn env() -> PresentEnv {
        PresentEnv::default()
    }

    #[test]
    fn reference_ddu_renders_dashes_for_unpublished_values() {
        let snapshot = RaceSnapshot::default();
        let view = Ddu::present(&snapshot, &DduSettings::default(), &env());
        assert_eq!((view.rows, view.columns), (4, 14));
        let tc = view
            .cells
            .iter()
            .find(|c| c.id.as_ref() == "tc")
            .map(|c| c.view.clone());
        match tc {
            Some(CellView::Value {
                text, unavailable, ..
            }) => {
                assert_eq!(text.as_ref(), "--");
                assert!(unavailable);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn raw_variables_and_colour_rules_apply() {
        let catalog = Arc::new(VarCatalog::new(vec![VarMeta::new(
            "dcTractionControl",
            "",
            VarKind::Float,
        )]));
        let snapshot = RaceSnapshot {
            vars: VarTable::new(catalog, vec![3.0]),
            ..RaceSnapshot::default()
        };
        // A fresh library so the cell cache from other tests does not apply.
        let env = PresentEnv {
            ddus: Arc::new(DduLibrary::default()),
            ..PresentEnv::default()
        };
        let view = Ddu::present(&snapshot, &DduSettings::default(), &env);
        let tc = view
            .cells
            .iter()
            .find(|c| c.id.as_ref() == "tc")
            .map(|c| c.view.clone());
        match tc {
            Some(CellView::Value { text, style, .. }) => {
                assert_eq!(text.as_ref(), "3");
                assert!(style.background.is_some());
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn library_skips_unreadable_tables() {
        let good = match toml::Value::try_from(DduDefinition::new("Mine", 2, 2)) {
            Ok(toml::Value::Table(table)) => table,
            _ => panic!("serialise"),
        };
        let bad: toml::Table = toml::from_str("rows = \"x\"").unwrap();
        let (library, skipped) = DduLibrary::from_tables(&[good, bad]);
        assert_eq!(skipped, 1);
        assert_eq!(library.definitions().count(), 1);
        assert_eq!(library.select("Mine", None).definition.name, "Mine");
        assert_eq!(
            library.select("Missing", None).definition.name,
            "Reference DDU"
        );
    }
}
