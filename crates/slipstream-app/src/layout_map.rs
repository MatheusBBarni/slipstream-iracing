//! The layout map on the settings window's Layout page (EDIT-01, PLAT-23):
//! every connected screen drawn to scale with the active profile's widgets
//! on it. Dragging a widget moves it, onto another screen too, without
//! entering edit mode or running the sim. The Screen lists next to it give
//! the same move a keyboard path.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, ClickEvent, Context, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, canvas, div, px, relative,
};
use slipstream_config::{LogicalRect, WidgetInstance, WidgetKind};

use crate::controller::controller;
use crate::screens::Screen;

/// Snap step for positions dropped on the map, the same as edit mode (EDIT-01).
const SNAP: f64 = 8.0;
/// Space around the screens, as a share of the larger side of their union.
const MARGIN: f64 = 0.04;
/// Extra space above the screens for their names, in margins.
const LABEL_BAND: f64 = 2.0;
/// The map's width over height is kept in this range, so one tall screen or
/// a row of three wide ones still gives a usable map.
const MIN_ASPECT: f64 = 1.6;
const MAX_ASPECT: f64 = 3.2;
/// Pointer travel, in window pixels, before a press becomes a drag.
const DRAG_THRESHOLD: f32 = 3.0;
/// Smallest drawn height of a widget box, in pixels: one line of its name
/// plus the selection border.
const MIN_BOX_HEIGHT: f32 = 20.0;

/// A rectangle in global logical coordinates, the space screens live in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Area {
    fn of(screen: &Screen) -> Self {
        let (x, y) = screen.origin();
        let (width, height) = screen.size();
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn contains(&self, (px, py): (f64, f64)) -> bool {
        px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height
    }

    /// Squared distance from a point to the nearest edge (0 inside).
    fn distance2(&self, (px, py): (f64, f64)) -> f64 {
        let dx = (self.x - px).max(0.0).max(px - (self.x + self.width));
        let dy = (self.y - py).max(0.0).max(py - (self.y + self.height));
        dx * dx + dy * dy
    }
}

/// The part of global space the map shows: every screen, a margin, a band
/// above for screen names, and padding to keep the aspect ratio in range.
/// Also returns the margin, in global units.
fn frame(screens: &[Area]) -> (Area, f64) {
    let Some(first) = screens.first() else {
        let area = Area {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        return (area, 0.0);
    };
    let (mut left, mut top) = (first.x, first.y);
    let (mut right, mut bottom) = (first.x + first.width, first.y + first.height);
    for s in &screens[1..] {
        left = left.min(s.x);
        top = top.min(s.y);
        right = right.max(s.x + s.width);
        bottom = bottom.max(s.y + s.height);
    }
    let margin = (right - left).max(bottom - top).max(1.0) * MARGIN;
    let mut area = Area {
        x: left - margin,
        y: top - margin * (1.0 + LABEL_BAND),
        width: right - left + 2.0 * margin,
        height: bottom - top + margin * (2.0 + LABEL_BAND),
    };
    let aspect = area.width / area.height;
    if aspect < MIN_ASPECT {
        let width = area.height * MIN_ASPECT;
        area.x -= (width - area.width) / 2.0;
        area.width = width;
    } else if aspect > MAX_ASPECT {
        let height = area.width / MAX_ASPECT;
        area.y -= (height - area.height) / 2.0;
        area.height = height;
    }
    (area, margin)
}

/// The screen a widget whose centre is at `point` lands on: the one that
/// contains it, else the nearest.
fn drop_target(screens: &[Area], point: (f64, f64)) -> Option<usize> {
    screens.iter().position(|s| s.contains(point)).or_else(|| {
        screens
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.distance2(point).total_cmp(&b.distance2(point)))
            .map(|(i, _)| i)
    })
}

/// The widget's rect on `screen` for a drop with its top-left corner at the
/// global point `at`, snapped to the grid and kept inside the screen.
fn dropped_rect(screen: Area, at: (f64, f64), size: (f64, f64)) -> LogicalRect {
    let snap = |v: f64| (v / SNAP).round() * SNAP;
    LogicalRect::new(snap(at.0 - screen.x), snap(at.1 - screen.y), size.0, size.1)
        .clamped_inside(screen.width, screen.height)
}

struct Drag {
    id: String,
    /// Where the pointer went down, in window pixels.
    start: Point<Pixels>,
    /// The pointer's offset from the widget's top-left, in global units.
    grab: (f64, f64),
    /// The widget's top-left now, in global units.
    at: (f64, f64),
    size: (f64, f64),
    moved: bool,
}

/// One widget as the map draws it.
struct Placed {
    id: String,
    label: SharedString,
    area: Area,
    enabled: bool,
    locked: bool,
}

pub struct LayoutMap {
    selected: Option<String>,
    drag: Option<Drag>,
    /// Where the last right click on the map landed, in global units.
    menu_at: Option<(f64, f64)>,
    /// The map's bounds in window pixels, from the last paint.
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The global area the last render showed.
    frame: Area,
    _observe: Option<Subscription>,
}

impl LayoutMap {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let observe = controller(cx).map(|c| cx.observe(&c, |_, _, cx| cx.notify()));
        Self {
            selected: None,
            drag: None,
            menu_at: None,
            bounds: Rc::new(Cell::new(Bounds::default())),
            frame: frame(&[]).0,
            _observe: observe,
        }
    }

    /// A window position in global logical units.
    fn to_global(&self, position: Point<Pixels>) -> Option<(f64, f64)> {
        let bounds = self.bounds.get();
        let (w, h) = (
            f64::from(f32::from(bounds.size.width)),
            f64::from(f32::from(bounds.size.height)),
        );
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let x = f64::from(f32::from(position.x - bounds.origin.x)) / w;
        let y = f64::from(f32::from(position.y - bounds.origin.y)) / h;
        Some((
            self.frame.x + x * self.frame.width,
            self.frame.y + y * self.frame.height,
        ))
    }

    fn press(&mut self, placed: &Placed, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if event.click_count >= 2 {
            self.drag = None;
            crate::settings::inspect(placed.id.clone(), cx);
            return;
        }
        self.selected = Some(placed.id.clone());
        self.drag = match (placed.locked, self.to_global(event.position)) {
            (false, Some(pointer)) => Some(Drag {
                id: placed.id.clone(),
                start: event.position,
                grab: (pointer.0 - placed.area.x, pointer.1 - placed.area.y),
                at: (placed.area.x, placed.area.y),
                size: (placed.area.width, placed.area.height),
                moved: false,
            }),
            _ => None,
        };
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(pointer) = self.to_global(event.position) else {
            return;
        };
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        if !drag.moved {
            let travel = event.position - drag.start;
            if f32::from(travel.x).abs() < DRAG_THRESHOLD
                && f32::from(travel.y).abs() < DRAG_THRESHOLD
            {
                return;
            }
            drag.moved = true;
        }
        drag.at = (pointer.0 - drag.grab.0, pointer.1 - drag.grab.1);
        cx.notify();
    }

    /// Actions for the selected widget, so it can be opened, turned off or
    /// removed without finding its page (EDIT-04). Each is one undo step.
    fn selection_bar(
        &self,
        chosen: Option<(String, &'static str, bool)>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let muted = cx.theme().muted_foreground;
        let Some((id, name, enabled)) = chosen else {
            return h_flex()
                .min_h(px(28.))
                .text_sm()
                .text_color(muted)
                .child("Select a widget to open its settings, turn it off or remove it.");
        };
        let (open, toggle, remove) = (id.clone(), id.clone(), id);
        h_flex()
            .min_h(px(28.))
            .gap_2()
            .text_sm()
            .child(div().flex_1().truncate().child(format!("{name} selected")))
            .child(
                Button::new("map-open")
                    .small()
                    .outline()
                    .label("Open settings")
                    .on_click(move |_, _, cx| crate::settings::inspect(open.clone(), cx)),
            )
            .child(
                Button::new("map-toggle")
                    .small()
                    .outline()
                    .label(if enabled { "Turn off" } else { "Turn on" })
                    .on_click(move |_, _, cx| {
                        if let Some(c) = controller(cx) {
                            let id = toggle.clone();
                            c.update(cx, |c, cx| {
                                c.edit_widget(&id, cx, |w| w.enabled = !w.enabled)
                            });
                        }
                    }),
            )
            .child(
                Button::new("map-remove")
                    .small()
                    .outline()
                    .danger()
                    .label("Remove")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = None;
                        if let Some(c) = controller(cx) {
                            let id = remove.clone();
                            c.update(cx, |c, cx| {
                                c.edit_profile(cx, |p| {
                                    p.remove_widget(&id);
                                })
                            });
                        }
                        cx.notify();
                    })),
            )
    }

    /// A widget box's content, with its right-click menu: the same actions as
    /// the selection bar, plus lock. A right click also selects the widget.
    fn widget_menu(
        &self,
        placed: &Placed,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = placed.id.clone();
        let (enabled, locked) = (placed.enabled, placed.locked);
        let map = cx.entity().downgrade();
        let select = id.clone();
        div()
            .id(SharedString::from(format!("map-menu-{id}")))
            .size_full()
            .px_1()
            .truncate()
            .child(label)
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if event.button == MouseButton::Right {
                    this.drag = None;
                    this.selected = Some(select.clone());
                    cx.notify();
                }
            }))
            .context_menu(move |menu, _, _| {
                let edit = |id: &String, f: fn(&mut WidgetInstance)| {
                    let id = id.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        if let Some(c) = controller(cx) {
                            c.update(cx, |c, cx| c.edit_widget(&id, cx, f));
                        }
                    }
                };
                let open = id.clone();
                let remove = id.clone();
                let map = map.clone();
                menu.item(
                    PopupMenuItem::new("Open settings")
                        .on_click(move |_, _, cx| crate::settings::inspect(open.clone(), cx)),
                )
                .item(
                    PopupMenuItem::new(if enabled { "Turn off" } else { "Turn on" })
                        .on_click(edit(&id, |w| w.enabled = !w.enabled)),
                )
                .item(
                    PopupMenuItem::new(if locked { "Unlock" } else { "Lock in place" })
                        .on_click(edit(&id, |w| w.locked = !w.locked)),
                )
                .separator()
                .item(PopupMenuItem::new("Remove").on_click(move |_, _, cx| {
                    if let Some(map) = map.upgrade() {
                        map.update(cx, |map, cx| {
                            map.selected = None;
                            cx.notify();
                        });
                    }
                    if let Some(c) = controller(cx) {
                        let id = remove.clone();
                        c.update(cx, |c, cx| {
                            c.edit_profile(cx, |p| {
                                p.remove_widget(&id);
                            })
                        });
                    }
                }))
            })
    }

    /// Adds `kind` where the map was right-clicked, on the screen under that
    /// point (or the nearest one), and selects it.
    fn add_at_menu(&mut self, kind: WidgetKind, cx: &mut Context<Self>) {
        let Some(at) = self.menu_at.take() else {
            return;
        };
        let Some(c) = controller(cx) else {
            return;
        };
        let screens: Vec<Screen> = c.read(cx).screens().to_vec();
        let areas: Vec<Area> = screens.iter().map(Area::of).collect();
        let Some(i) = drop_target(&areas, at) else {
            return;
        };
        let (Some(screen), Some(area)) = (screens.get(i), areas.get(i)) else {
            return;
        };
        let rect = dropped_rect(*area, at, kind.default_size());
        let key = screen.key.clone();
        self.selected = c.update(cx, |c, cx| {
            c.add_widget_at(kind, &key, (rect.x, rect.y), cx)
        });
        cx.notify();
    }

    fn drop(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if !drag.moved {
            return;
        }
        let screens: Vec<Screen> = controller(cx)
            .map(|c| c.read(cx).screens().to_vec())
            .unwrap_or_default();
        let areas: Vec<Area> = screens.iter().map(Area::of).collect();
        let centre = (drag.at.0 + drag.size.0 / 2.0, drag.at.1 + drag.size.1 / 2.0);
        if let Some(i) = drop_target(&areas, centre)
            && let (Some(screen), Some(area)) = (screens.get(i), areas.get(i))
            && let Some(c) = controller(cx)
        {
            let rect = dropped_rect(*area, drag.at, drag.size);
            let key = screen.key.clone();
            c.update(cx, |c, cx| c.place_widget(&drag.id, &key, rect, cx));
        }
        cx.notify();
    }
}

impl Render for LayoutMap {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (screens, widgets) = controller(cx)
            .map(|c| {
                let c = c.read(cx);
                let widgets = c.active().map(|p| p.widgets.clone()).unwrap_or_default();
                (c.screens().to_vec(), widgets)
            })
            .unwrap_or_default();
        let areas: Vec<Area> = screens.iter().map(Area::of).collect();
        let margin;
        (self.frame, margin) = frame(&areas);
        let view = self.frame;
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !widgets.iter().any(|w| &w.id == id))
        {
            self.selected = None;
        }

        let placed: Vec<Placed> = widgets
            .iter()
            .filter_map(|w| {
                let screen = areas
                    .iter()
                    .zip(&screens)
                    .find(|(_, s)| s.key == w.monitor)
                    .map(|(a, _)| *a)?;
                let mut area = Area {
                    x: screen.x + w.rect.x,
                    y: screen.y + w.rect.y,
                    width: w.rect.width,
                    height: w.rect.height,
                };
                if let Some(drag) = self.drag.as_ref().filter(|d| d.id == w.id && d.moved) {
                    (area.x, area.y) = drag.at;
                }
                Some(Placed {
                    id: w.id.clone(),
                    label: w.kind.display_name().into(),
                    area,
                    enabled: w.enabled,
                    locked: w.locked,
                })
            })
            .collect();

        // Fractions of the map for an area, as GPUI relative lengths.
        let place = move |area: Area, el: gpui_kit::Div| {
            el.absolute()
                .left(relative(((area.x - view.x) / view.width) as f32))
                .top(relative(((area.y - view.y) / view.height) as f32))
                .w(relative((area.width / view.width) as f32))
                .h(relative((area.height / view.height) as f32))
        };

        let chosen = self
            .selected
            .as_ref()
            .and_then(|id| widgets.iter().find(|w| &w.id == id))
            .map(|w| (w.id.clone(), w.kind.display_name(), w.enabled));
        let bar = self.selection_bar(chosen, cx);

        let bounds = self.bounds.clone();
        let dragging = self.drag.as_ref().is_some_and(|d| d.moved);
        let map = div()
            .id("layout-map")
            .relative()
            .w_full()
            .aspect_ratio((view.width / view.height) as f32)
            .overflow_hidden()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .when(dragging, |el| el.cursor_grabbing())
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .children(
                screens
                    .iter()
                    .zip(&areas)
                    .enumerate()
                    .flat_map(|(i, (screen, area))| {
                        // The name sits in the band above the screen, so widgets
                        // never cover it.
                        let band = Area {
                            y: area.y - margin * LABEL_BAND,
                            height: margin * LABEL_BAND,
                            ..*area
                        };
                        let name = place(band, div())
                            .flex()
                            .items_end()
                            .pb_0p5()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(div().truncate().child(format!(
                                "{} · {}×{}",
                                screen.name(i + 1),
                                screen.key.width,
                                screen.key.height
                            )));
                        let body = place(*area, div())
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background);
                        [name, body]
                    }),
            )
            .children(placed.into_iter().map(|w| {
                let selected = self.selected.as_deref() == Some(w.id.as_str());
                let mut status = Vec::new();
                if !w.enabled {
                    status.push("off");
                }
                if w.locked {
                    status.push("locked");
                }
                let label: SharedString = if status.is_empty() {
                    w.label.clone()
                } else {
                    format!("{} · {}", w.label, status.join(", ")).into()
                };
                let id = SharedString::from(format!("map-{}", w.id));
                let locked = w.locked;
                let area = w.area;
                let tip = label.clone();
                place(area, div())
                    .id(id)
                    // Thin widgets such as the Session Header are only a few
                    // pixels tall at map scale: grow the box down so its name
                    // fits, and name it in a tooltip when the width cuts it.
                    .min_h(px(MIN_BOX_HEIGHT))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .overflow_hidden()
                    .rounded(theme.radius)
                    .bg(theme.accent)
                    .text_color(theme.accent_foreground)
                    .text_xs()
                    .map(|el| {
                        if selected {
                            el.border_2().border_color(theme.primary)
                        } else {
                            el.border_1().border_color(theme.border)
                        }
                    })
                    .when(!w.enabled, |el| el.opacity(0.5))
                    .when(!locked && !dragging, |el| el.cursor_grab())
                    .child(self.widget_menu(&w, label, cx))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.press(&w, event, cx)
                        }),
                    )
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.selected = None;
                    this.drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(Self::drag_to))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.drop(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.drop(cx)),
            )
            // Capture runs before any menu opens: remember where the right
            // click landed, for "Add a widget here".
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                if event.button == MouseButton::Right {
                    this.menu_at = this.to_global(event.position);
                }
            }))
            .context_menu({
                let map = cx.entity().downgrade();
                move |menu, _, _| {
                    let menu = menu.label("Add a widget here");
                    WidgetKind::ALL.into_iter().fold(menu, |menu, kind| {
                        let map = map.clone();
                        menu.item(PopupMenuItem::new(kind.display_name()).on_click(
                            move |_, _, cx| {
                                if let Some(map) = map.upgrade() {
                                    map.update(cx, |map, cx| map.add_at_menu(kind, cx));
                                }
                            },
                        ))
                    })
                }
            });
        v_flex().w_full().gap_2().child(map).child(bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn frame_covers_every_screen_with_a_margin() {
        let screens = [
            area(0.0, 0.0, 2560.0, 1440.0),
            area(2560.0, 200.0, 1920.0, 1080.0),
        ];
        let (f, _) = frame(&screens);
        for s in &screens {
            assert!(f.x < s.x && f.y < s.y, "{f:?}");
            assert!(f.x + f.width > s.x + s.width, "{f:?}");
            assert!(f.y + f.height > s.y + s.height, "{f:?}");
        }
        let aspect = f.width / f.height;
        assert!(
            (MIN_ASPECT..=MAX_ASPECT + 1e-9).contains(&aspect),
            "{aspect}"
        );
    }

    #[test]
    fn frame_keeps_a_usable_aspect_for_one_tall_screen() {
        let (f, _) = frame(&[area(0.0, 0.0, 1080.0, 1920.0)]);
        assert!((f.width / f.height - MIN_ASPECT).abs() < 1e-9);
    }

    #[test]
    fn drop_lands_on_the_screen_under_the_centre_else_the_nearest() {
        let screens = [
            area(0.0, 0.0, 1920.0, 1080.0),
            area(1920.0, 0.0, 1920.0, 1080.0),
        ];
        assert_eq!(drop_target(&screens, (100.0, 100.0)), Some(0));
        assert_eq!(drop_target(&screens, (2000.0, 500.0)), Some(1));
        // Below the second screen, in the map's margin.
        assert_eq!(drop_target(&screens, (3000.0, 1200.0)), Some(1));
        assert_eq!(drop_target(&[], (0.0, 0.0)), None);
    }

    #[test]
    fn dropped_rect_is_snapped_and_kept_on_screen() {
        let screen = area(1920.0, 0.0, 1920.0, 1080.0);
        let rect = dropped_rect(screen, (1920.0 + 101.0, 13.0), (300.0, 200.0));
        assert_eq!((rect.x, rect.y), (104.0, 16.0));
        assert_eq!((rect.width, rect.height), (300.0, 200.0));
        // Past the right edge: pulled back inside.
        let rect = dropped_rect(screen, (1920.0 + 1800.0, -50.0), (300.0, 200.0));
        assert!(rect.x + rect.width <= 1920.0 && rect.y >= 0.0, "{rect:?}");
    }
}
