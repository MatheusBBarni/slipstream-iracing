//! W10 Track Map: the recorded track outline, each car as a dot with its
//! position or number, the player in the accent colour, class colours and
//! start/finish and pit box markers.
//!
//! The outline is one stroke path; dots are positioned elements so their
//! labels use ordinary text layout. Paths are recorded from the player's own
//! laps (no sim-exported maps are shipped).

use std::sync::Arc;

use gpui_kit::InteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement, PathBuilder, SharedString, Styled,
    Window, div, point, px, relative,
};
use serde::{Deserialize, Serialize};
use slipstream_config::WidgetKind;
use slipstream_model::RaceSnapshot;
use slipstream_model::track_map::TrackPath;

use crate::palette::{HudPalette, data_colour};
use crate::parts::canvas;
use crate::parts::{caption, panel};
use crate::rate::hz;
use crate::settings::{ChoiceOption, FieldKind, SettingField, WidgetSettings, clamp_f32};
use crate::widget::{PresentEnv, Widget};

const LABELS: &[ChoiceOption] = &[
    ChoiceOption::new("position", "Position"),
    ChoiceOption::new("number", "Car number"),
    ChoiceOption::new("none", "None"),
];

/// Track map settings (W10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct TrackMapSettings {
    /// Dot diameter in rem.
    pub dot_size: f32,
    /// `position`, `number` or `none`.
    pub labels: String,
    /// Rotation in degrees.
    pub rotation: f32,
    /// Dim cars outside the player's class.
    pub highlight_own_class: bool,
}

impl Default for TrackMapSettings {
    fn default() -> Self {
        Self {
            dot_size: 1.25,
            labels: "position".into(),
            rotation: 0.0,
            highlight_own_class: false,
        }
    }
}

impl WidgetSettings for TrackMapSettings {
    fn schema() -> &'static [SettingField] {
        const FIELDS: &[SettingField] = &[
            SettingField::new(
                "dot_size",
                "Dot size",
                FieldKind::Number {
                    min: 0.5,
                    max: 2.5,
                    step: 0.25,
                },
            ),
            SettingField::new("labels", "Dot labels", FieldKind::Choice(LABELS)),
            SettingField::new(
                "rotation",
                "Rotation (degrees)",
                FieldKind::Number {
                    min: -180.0,
                    max: 180.0,
                    step: 15.0,
                },
            ),
            SettingField::new(
                "highlight_own_class",
                "Highlight own class",
                FieldKind::Toggle,
            ),
        ];
        FIELDS
    }

    fn normalise(&mut self) {
        clamp_f32(&mut self.dot_size, 0.5, 2.5, 1.25);
        clamp_f32(&mut self.rotation, -180.0, 180.0, 0.0);
    }
}

/// One dot, in normalised coordinates inside the map's square.
#[derive(Debug, Clone, PartialEq)]
pub struct MapDot {
    pub car_ix: usize,
    pub x: f32,
    pub y: f32,
    pub label: SharedString,
    pub class_colour: u32,
    pub is_player: bool,
    pub dimmed: bool,
}

/// What the track map shows.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackMapView {
    /// No path for this track yet; recording progress 0..1 while the first
    /// clean lap is captured.
    Recording(Option<f32>),
    Map {
        /// Outline points, already rotated and fitted into 0..1.
        outline: Arc<Vec<[f32; 2]>>,
        start_finish: [f32; 2],
        pit_box: Option<[f32; 2]>,
        dots: Vec<MapDot>,
    },
}

/// Rotates and fits a path into the unit square with a margin, keeping its
/// aspect ratio. Returns the transform for further points.
struct Fit {
    sin: f32,
    cos: f32,
    min: [f32; 2],
    scale: f32,
    offset: [f32; 2],
}

const MARGIN: f32 = 0.06;

impl Fit {
    fn new(path: &TrackPath, degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let rotate = |p: [f32; 2]| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos];
        let mut min = [f32::MAX, f32::MAX];
        let mut max = [f32::MIN, f32::MIN];
        for p in path.points.iter().map(|p| rotate(*p)) {
            min = [min[0].min(p[0]), min[1].min(p[1])];
            max = [max[0].max(p[0]), max[1].max(p[1])];
        }
        let span = [(max[0] - min[0]).max(1e-6), (max[1] - min[1]).max(1e-6)];
        let scale = (1.0 - 2.0 * MARGIN) / span[0].max(span[1]);
        let offset = [(1.0 - span[0] * scale) * 0.5, (1.0 - span[1] * scale) * 0.5];
        Self {
            sin,
            cos,
            min,
            scale,
            offset,
        }
    }

    fn apply(&self, p: [f32; 2]) -> [f32; 2] {
        let r = [
            p[0] * self.cos - p[1] * self.sin,
            p[0] * self.sin + p[1] * self.cos,
        ];
        [
            (r[0] - self.min[0]) * self.scale + self.offset[0],
            (r[1] - self.min[1]) * self.scale + self.offset[1],
        ]
    }
}

/// W10.
pub struct TrackMap;

impl Widget for TrackMap {
    type Settings = TrackMapSettings;
    type View = TrackMapView;

    const KIND: WidgetKind = WidgetKind::TrackMap;
    const DEFAULT_HZ: u32 = hz::TRACK_MAP;

    fn present(
        snapshot: &RaceSnapshot,
        settings: &TrackMapSettings,
        _: &PresentEnv,
    ) -> TrackMapView {
        let map = &snapshot.track_map;
        let Some(path) = map.path.as_ref().filter(|p| p.points.len() >= 2) else {
            return TrackMapView::Recording(map.recording);
        };
        let fit = Fit::new(path, settings.rotation);
        let player_class = map.cars.iter().find(|c| c.is_player).map(|c| c.class_id);
        let mut dots: Vec<MapDot> = map
            .cars
            .iter()
            .map(|car| {
                let [x, y] = fit.apply(path.point_at(car.lap_dist_pct));
                MapDot {
                    car_ix: car.car_ix,
                    x,
                    y,
                    label: match settings.labels.as_str() {
                        "number" => car.car_number.clone().into(),
                        "none" => SharedString::default(),
                        _ if car.position > 0 => car.position.to_string().into(),
                        _ => SharedString::default(),
                    },
                    class_colour: car.class_colour,
                    is_player: car.is_player,
                    dimmed: car.on_pit_road
                        || (settings.highlight_own_class
                            && player_class.is_some_and(|c| c != car.class_id)),
                }
            })
            .collect();
        // The player draws last, on top.
        dots.sort_by_key(|d| d.is_player);
        TrackMapView::Map {
            outline: Arc::new(path.points.iter().map(|p| fit.apply(*p)).collect()),
            start_finish: fit.apply(path.point_at(0.0)),
            pit_box: map.pit_box_pct.map(|pct| fit.apply(path.point_at(pct))),
            dots,
        }
    }

    fn render(
        view: &TrackMapView,
        settings: &TrackMapSettings,
        palette: &HudPalette,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let (outline, start_finish, pit_box, dots) = match view {
            TrackMapView::Recording(progress) => {
                let text = match progress {
                    Some(p) => format!("Recording the track: {:.0}%", p * 100.0),
                    None => "Drive one clean lap to draw the map.".to_owned(),
                };
                return panel(palette)
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_3()
                    .child(caption(text, palette))
                    .into_any_element();
            }
            TrackMapView::Map {
                outline,
                start_finish,
                pit_box,
                dots,
            } => (outline.clone(), *start_finish, *pit_box, dots),
        };
        let track = palette.foreground.opacity(0.8);
        let marker = palette.foreground;
        let pit = palette.info;
        let dot = settings.dot_size;

        // A square area centred in the widget.
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                panel(palette)
                    .relative()
                    .h_full()
                    .w_auto()
                    .aspect_ratio(1.0)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let side = bounds.size.width.min(bounds.size.height);
                                let at = |p: [f32; 2]| {
                                    point(
                                        bounds.origin.x + side * p[0],
                                        bounds.origin.y + side * p[1],
                                    )
                                };
                                let mut builder = PathBuilder::stroke(px(3.0));
                                if let Some(first) = outline.first() {
                                    builder.move_to(at(*first));
                                    for p in outline.iter().skip(1) {
                                        builder.line_to(at(*p));
                                    }
                                    builder.close();
                                }
                                if let Ok(path) = builder.build() {
                                    window.paint_path(path, track);
                                }
                                // Start/finish: a short bar across the line.
                                let sf = at(start_finish);
                                let mut bar = PathBuilder::stroke(px(4.0));
                                bar.move_to(point(sf.x - px(6.0), sf.y));
                                bar.line_to(point(sf.x + px(6.0), sf.y));
                                if let Ok(path) = bar.build() {
                                    window.paint_path(path, marker);
                                }
                                if let Some(pb) = pit_box {
                                    let pb = at(pb);
                                    let mut tick = PathBuilder::stroke(px(3.0));
                                    tick.move_to(point(pb.x, pb.y - px(6.0)));
                                    tick.line_to(point(pb.x, pb.y + px(6.0)));
                                    if let Ok(path) = tick.build() {
                                        window.paint_path(path, pit);
                                    }
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .children(dots.iter().map(|d| {
                        let colour = if d.is_player {
                            palette.player
                        } else {
                            data_colour(d.class_colour, palette.foreground)
                        };
                        div()
                            .id(("map-dot", d.car_ix))
                            .absolute()
                            .left(relative(d.x))
                            .top(relative(d.y))
                            .size(gpui_kit::rems(dot))
                            .ml(gpui_kit::rems(-dot / 2.0))
                            .mt(gpui_kit::rems(-dot / 2.0))
                            .rounded_full()
                            .bg(colour)
                            .border_1()
                            .border_color(palette.surface.opacity(1.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(gpui_kit::rems(dot * 0.6))
                            .font_weight(FontWeight::BOLD)
                            .text_color(palette.player_foreground)
                            .when(d.dimmed, |this| this.opacity(0.45))
                            .child(d.label.clone())
                    })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::snapshot::MapCar;

    fn square() -> Arc<TrackPath> {
        let points = (0..100)
            .map(|i| {
                let t = i as f32 / 100.0 * std::f32::consts::TAU;
                [0.5 + 0.5 * t.cos(), 0.5 + 0.25 * t.sin()]
            })
            .collect();
        Arc::new(TrackPath {
            track_id: 1,
            points,
            aspect: 2.0,
        })
    }

    #[test]
    fn dots_fit_inside_the_unit_square_with_the_player_last() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.track_map.path = Some(square());
        snapshot.track_map.cars = vec![
            MapCar {
                car_ix: 1,
                lap_dist_pct: 0.1,
                position: 2,
                car_number: "7".into(),
                class_id: 1,
                class_colour: 0,
                is_player: true,
                on_pit_road: false,
            },
            MapCar {
                car_ix: 2,
                lap_dist_pct: 0.6,
                position: 1,
                car_number: "9".into(),
                class_id: 1,
                class_colour: 0,
                is_player: false,
                on_pit_road: false,
            },
        ];
        let view = TrackMap::present(
            &snapshot,
            &TrackMapSettings::default(),
            &PresentEnv::default(),
        );
        let TrackMapView::Map { dots, outline, .. } = view else {
            panic!("expected a map");
        };
        assert!(dots.last().is_some_and(|d| d.is_player));
        let points: Vec<[f32; 2]> = outline
            .iter()
            .copied()
            .chain(dots.iter().map(|d| [d.x, d.y]))
            .collect();
        for p in points {
            assert!((0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]));
        }
    }

    #[test]
    fn recording_without_a_path() {
        let mut snapshot = RaceSnapshot::default();
        snapshot.track_map.recording = Some(0.4);
        let view = TrackMap::present(
            &snapshot,
            &TrackMapSettings::default(),
            &PresentEnv::default(),
        );
        assert_eq!(view, TrackMapView::Recording(Some(0.4)));
    }
}
