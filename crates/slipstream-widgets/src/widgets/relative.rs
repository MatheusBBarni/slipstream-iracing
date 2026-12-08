//! W4 Relative: the cars around the player on track, with gaps in seconds,
//! coloured by lap relationship (lapping, lapped, same lap, in pit).

use std::sync::Arc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, SharedString, Styled, Window, div,
    relative as fraction,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::format;
use slipstream_model::relative::{LapStatus, window};

use crate::palette::{HudPalette, data_colour};
use crate::parts::{badge, caption, figure, panel};
use crate::rate::hz;
use crate::settings::{FieldKind, SettingField, WidgetSettings, clamp_u32};
use crate::widget::{PresentEnv, Widget};

/// Relative settings (W4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct RelativeSettings {
    pub cars_ahead: u32,
    pub cars_behind: u32,
    pub show_licence: bool,
    pub show_irating: bool,
    pub show_brand: bool,
    /// A strip under the rows showing every car's lap position.
    pub minimap: bool,
}

impl Default for RelativeSettings {
    fn default() -> Self {
        Self {
            cars_ahead: 3,
            cars_behind: 3,
            show_licence: true,
            show_irating: true,
            show_brand: false,
            minimap: true,
        }
    }
}

impl WidgetSettings for RelativeSettings {
    fn schema() -> &'static [SettingField] {
        const COUNT: FieldKind = FieldKind::Integer {
            min: 0,
            max: 8,
            step: 1,
        };
        const FIELDS: &[SettingField] = &[
            SettingField::new("cars_ahead", "Cars ahead", COUNT),
            SettingField::new("cars_behind", "Cars behind", COUNT),
            SettingField::new("show_licence", "Licence", FieldKind::Toggle),
            SettingField::new("show_irating", "iRating", FieldKind::Toggle),
            SettingField::new("show_brand", "Car brand", FieldKind::Toggle),
            SettingField::new("minimap", "Track strip", FieldKind::Toggle),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_u32(&mut self.cars_ahead, 0, 8);
        clamp_u32(&mut self.cars_behind, 0, 8);
    }
}

/// How a relative row is coloured. The tone is always paired with text: a
/// `+1L`/`-1L` marker or the `PIT` badge (NFR-30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowTone {
    SameLap,
    Lapping,
    Lapped,
    InPit,
}

/// One relative row.
#[derive(Debug, Clone, PartialEq)]
pub struct RelativeRowView {
    pub car_ix: usize,
    pub position: SharedString,
    pub number: SharedString,
    pub driver: SharedString,
    pub licence: SharedString,
    pub licence_colour: u32,
    pub irating: SharedString,
    pub brand: SharedString,
    pub class_colour: u32,
    pub gap: SharedString,
    pub lap_marker: SharedString,
    pub tone: RowTone,
    pub is_player: bool,
}

/// A car on the minimap strip: `offset` in `-0.5..0.5` lap, player at 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripCar {
    pub offset: f32,
    pub tone: RowTone,
    pub is_player: bool,
}

/// What the relative shows.
#[derive(Debug, Clone, PartialEq)]
pub struct RelativeView {
    pub rows: Arc<Vec<RelativeRowView>>,
    pub strip: Arc<Vec<StripCar>>,
}

/// W4.
pub struct RelativeWidget;

fn tone(status: LapStatus, on_pit_road: bool) -> RowTone {
    if on_pit_road {
        RowTone::InPit
    } else {
        match status {
            LapStatus::Lapping => RowTone::Lapping,
            LapStatus::Lapped => RowTone::Lapped,
            _ => RowTone::SameLap,
        }
    }
}

impl Widget for RelativeWidget {
    type Settings = RelativeSettings;
    type View = RelativeView;

    const KIND: WidgetKind = WidgetKind::Relative;
    const DEFAULT_HZ: u32 = hz::RELATIVE;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &RelativeSettings,
        _: &PresentEnv,
    ) -> RelativeView {
        let rows = window(
            &snapshot.relative,
            settings.cars_ahead as usize,
            settings.cars_behind as usize,
        )
        .iter()
        .map(|row| {
            let driver = row.driver.as_deref();
            let tone = tone(row.lap_status, row.on_pit_road);
            RelativeRowView {
                car_ix: row.car_ix,
                position: if row.position > 0 {
                    row.position.to_string().into()
                } else {
                    format::MISSING.into()
                },
                number: driver.map_or_else(SharedString::default, |d| {
                    format!("#{}", d.car_number).into()
                }),
                driver: driver.map_or_else(
                    || SharedString::from(format::MISSING),
                    |d| d.short_name.clone().into(),
                ),
                licence: driver.map_or_else(SharedString::default, |d| {
                    format!("{} {}", d.licence_class, d.safety_rating).into()
                }),
                licence_colour: driver.map_or(0, |d| d.licence_colour),
                irating: driver
                    .map_or_else(SharedString::default, |d| format::irating(d.irating).into()),
                brand: driver.map_or_else(SharedString::default, |d| d.brand.clone().into()),
                class_colour: driver.map_or(0, |d| d.class_colour),
                gap: if row.is_player {
                    SharedString::default()
                } else {
                    format::delta(Some(-row.gap), 1).into()
                },
                lap_marker: match tone {
                    RowTone::Lapping => "+1L".into(),
                    RowTone::Lapped => "-1L".into(),
                    _ => SharedString::default(),
                },
                tone,
                is_player: row.is_player,
            }
        })
        .collect();

        let strip = snapshot
            .relative
            .iter()
            .map(|row| StripCar {
                offset: row.distance.clamp(-0.5, 0.5),
                tone: tone(row.lap_status, row.on_pit_road),
                is_player: row.is_player,
            })
            .collect();

        RelativeView {
            rows: Arc::new(rows),
            strip: Arc::new(strip),
        }
    }

    fn render(
        view: &RelativeView,
        settings: &RelativeSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let rows = view.rows.iter().map(|row| {
            let text = match row.tone {
                _ if row.is_player => palette.player_foreground,
                RowTone::SameLap => palette.foreground,
                RowTone::Lapping => palette.lapping,
                RowTone::Lapped => palette.lapped,
                RowTone::InPit => palette.muted_foreground,
            };
            div()
                .id(("relative", row.car_ix))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .h_6()
                .text_color(text)
                .when(row.is_player, |this| this.bg(palette.player))
                .when(row.tone == RowTone::InPit, |this| this.opacity(0.6))
                .child(
                    figure(row.position.clone())
                        .w_6()
                        .flex()
                        .justify_end()
                        .font_weight(FontWeight::BOLD)
                        .when(!row.is_player, |this| {
                            this.text_color(data_colour(row.class_colour, text))
                        }),
                )
                .child(figure(row.number.clone()).w_8())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(row.driver.clone()),
                )
                .when(row.tone == RowTone::InPit, |this| {
                    this.child(badge("PIT", palette.info, palette.flag.light_text))
                })
                .when(!row.lap_marker.is_empty(), |this| {
                    this.child(caption(row.lap_marker.clone(), palette).text_color(text))
                })
                .when(settings.show_brand, |this| {
                    this.child(badge(
                        row.brand.clone(),
                        palette.surface_raised,
                        palette.foreground,
                    ))
                })
                .when(settings.show_licence && !row.licence.is_empty(), |this| {
                    this.child(badge(
                        row.licence.clone(),
                        data_colour(row.licence_colour, palette.surface_raised),
                        palette.flag.light_text,
                    ))
                })
                .when(settings.show_irating, |this| {
                    this.child(figure(row.irating.clone()).w_10().flex().justify_end())
                })
                .child(
                    figure(row.gap.clone())
                        .w_12()
                        .flex()
                        .justify_end()
                        .font_weight(FontWeight::SEMIBOLD),
                )
        });

        let strip = settings.minimap.then(|| {
            div()
                .relative()
                .mx_2()
                .my_1()
                .h_3()
                .rounded_sm()
                .bg(palette.surface_raised)
                .children(view.strip.iter().map(|car| {
                    let colour = match car.tone {
                        _ if car.is_player => palette.player,
                        RowTone::SameLap => palette.foreground,
                        RowTone::Lapping => palette.lapping,
                        RowTone::Lapped => palette.lapped,
                        RowTone::InPit => palette.muted_foreground,
                    };
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w_1()
                        .rounded_sm()
                        .left(fraction(car.offset + 0.5))
                        .bg(colour)
                }))
        });

        panel(palette)
            .flex()
            .flex_col()
            .justify_center()
            .py_1()
            .children(rows)
            .children(strip)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::relative::RelativeRow;

    fn row(car_ix: usize, gap: f32, status: LapStatus, is_player: bool) -> RelativeRow {
        RelativeRow {
            car_ix,
            driver: None,
            position: car_ix as i32,
            class_position: car_ix as i32,
            gap,
            distance: gap / 100.0,
            lap_status: status,
            on_pit_road: false,
            is_player,
        }
    }

    #[test]
    fn rows_window_around_the_player_with_signed_gaps() {
        let snapshot = RaceSnapshot {
            relative: vec![
                row(4, 6.0, LapStatus::Lapping, false),
                row(2, 1.8, LapStatus::SameLap, false),
                row(1, 0.0, LapStatus::SameLap, true),
                row(3, -2.4, LapStatus::Lapped, false),
            ],
            ..RaceSnapshot::default()
        };
        let settings = RelativeSettings {
            cars_ahead: 1,
            cars_behind: 1,
            ..RelativeSettings::default()
        };
        let view = RelativeWidget::present(&snapshot, &settings, &PresentEnv::default());
        let cars: Vec<_> = view.rows.iter().map(|r| r.car_ix).collect();
        assert_eq!(cars, [2, 1, 3]);
        assert_eq!(view.rows[0].gap.as_ref(), "-1.8");
        assert_eq!(view.rows[2].gap.as_ref(), "+2.4");
        assert_eq!(view.rows[2].lap_marker.as_ref(), "-1L");
        assert_eq!(view.strip.len(), 4);
    }
}
