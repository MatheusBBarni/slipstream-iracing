//! W15 Telemetry Inspector: every SDK variable with unit, type and value,
//! filtered by name, plus the raw session YAML. A developer and power-user
//! tool, and the source of names for DDU bindings.

use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div,
    uniform_list,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;

use crate::palette::HudPalette;
use crate::parts::{caption, figure, panel};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings};
use crate::widget::{PresentEnv, Widget};

/// Inspector settings (W15).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct InspectorSettings {
    /// Case-insensitive name filter.
    pub filter: String,
    /// Show the session YAML instead of variables.
    pub show_yaml: bool,
}

impl WidgetSettings for InspectorSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new("filter", "Filter", FieldKind::Text),
            SettingField::new("show_yaml", "Session YAML", FieldKind::Toggle),
        ];
        FIELDS
    }
}

/// One variable row.
#[derive(Debug, Clone, PartialEq)]
pub struct VarRow {
    pub name: SharedString,
    pub unit: SharedString,
    pub kind: &'static str,
    pub value: SharedString,
}

/// What the inspector shows.
#[derive(Debug, Clone, PartialEq)]
pub enum InspectorView {
    Vars(Arc<Vec<VarRow>>),
    Yaml(Arc<Vec<SharedString>>),
}

/// Formats a value by its SDK type.
fn format_value(value: f64, kind: slipstream_model::input::VarKind) -> String {
    use slipstream_model::input::VarKind;
    if !value.is_finite() {
        return slipstream_model::format::MISSING.to_owned();
    }
    match kind {
        VarKind::Bool => if value != 0.0 { "true" } else { "false" }.to_owned(),
        VarKind::Bitfield => format!("0x{:08X}", value as i64 as u32),
        VarKind::Int | VarKind::Char => format!("{}", value as i64),
        _ => format!("{value:.4}"),
    }
}

/// W15.
pub struct TelemetryInspector;

impl Widget for TelemetryInspector {
    type Settings = InspectorSettings;
    type View = InspectorView;

    const KIND: WidgetKind = WidgetKind::TelemetryInspector;
    const DEFAULT_HZ: u32 = hz::STANDINGS;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &InspectorSettings,
        _: &PresentEnv,
    ) -> InspectorView {
        if settings.show_yaml {
            let lines = snapshot
                .session_yaml
                .as_deref()
                .unwrap_or("No session information yet.")
                .lines()
                .map(|line| SharedString::from(line.to_owned()))
                .collect();
            return InspectorView::Yaml(Arc::new(lines));
        }
        let filter = settings.filter.trim().to_ascii_lowercase();
        let vars = &snapshot.vars;
        let values = vars.values();
        let rows = vars
            .catalog()
            .iter()
            .enumerate()
            .filter(|(_, meta)| {
                filter.is_empty() || meta.name.to_ascii_lowercase().contains(&filter)
            })
            .map(|(ix, meta)| VarRow {
                name: meta.name.clone().into(),
                unit: meta.unit.clone().into(),
                kind: meta.kind.label(),
                value: values
                    .get(ix)
                    .map_or_else(
                        || slipstream_model::format::MISSING.to_owned(),
                        |v| format_value(*v, meta.kind),
                    )
                    .into(),
            })
            .collect();
        InspectorView::Vars(Arc::new(rows))
    }

    fn render(
        view: &InspectorView,
        _: &InspectorSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let p = *palette;
        let list = match view {
            InspectorView::Vars(rows) => {
                if rows.is_empty() {
                    return panel(palette)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(caption("No variables match the filter.", palette))
                        .into_any_element();
                }
                let rows = rows.clone();
                uniform_list("inspector-vars", rows.len(), move |range, _, _| {
                    range
                        .filter_map(|ix| rows.get(ix))
                        .map(|row| {
                            div()
                                .flex()
                                .gap_2()
                                .px_2()
                                .h_5()
                                .items_center()
                                .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                                .child(caption(row.unit.clone(), &p).w_12())
                                .child(caption(row.kind, &p).w_12())
                                .child(figure(row.value.clone()).w_24().flex().justify_end())
                        })
                        .collect::<Vec<_>>()
                })
                .flex_1()
                .min_h_0()
                .into_any_element()
            }
            InspectorView::Yaml(lines) => {
                let lines = lines.clone();
                uniform_list("inspector-yaml", lines.len(), move |range, _, _| {
                    range
                        .filter_map(|ix| lines.get(ix))
                        .map(|line| div().px_2().h_5().whitespace_nowrap().child(line.clone()))
                        .collect::<Vec<_>>()
                })
                .flex_1()
                .min_h_0()
                .into_any_element()
            }
        };
        panel(palette)
            .flex()
            .flex_col()
            .text_xs()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .bg(palette.surface_raised)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().flex_1().child("Variable"))
                    .child(div().w_12().child("Unit"))
                    .child(div().w_12().child("Type"))
                    .child(div().w_24().flex().justify_end().child("Value")),
            )
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::input::{VarCatalog, VarKind, VarMeta, VarTable};

    #[test]
    fn filters_and_formats_by_type() {
        let catalog = Arc::new(VarCatalog::new(vec![
            VarMeta::new("Speed", "m/s", VarKind::Float),
            VarMeta::new("SessionFlags", "irsdk_Flags", VarKind::Bitfield),
            VarMeta::new("OnPitRoad", "", VarKind::Bool),
        ]));
        let snapshot = RaceSnapshot {
            vars: VarTable::new(catalog, vec![12.5, 4.0, 1.0]),
            ..RaceSnapshot::default()
        };
        let settings = InspectorSettings {
            filter: "s".into(),
            show_yaml: false,
        };
        let InspectorView::Vars(rows) =
            TelemetryInspector::present(&snapshot, &settings, &PresentEnv::default())
        else {
            panic!("expected variables");
        };
        let names: Vec<_> = rows.iter().map(|r| r.name.as_ref()).collect();
        assert_eq!(names, ["Speed", "SessionFlags"]);
        assert_eq!(rows[1].value.as_ref(), "0x00000004");
    }
}
