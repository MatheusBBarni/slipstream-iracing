//! The HUD layer: every widget placed on one monitor, and the layout editor
//! (EDIT-01 to EDIT-10).
//!
//! [`HudLayer`] owns one [`WidgetView`] per placed widget, positions it at its
//! logical rectangle, shows or hides it by its visibility rule (PLAT-02/03)
//! and fans each snapshot out to the visible ones. Each widget decides on its
//! own rate whether to re-render, so the layer itself only re-renders when
//! the set of visible widgets or the layout changes.
//!
//! In edit mode the layer draws a frame around each widget and handles
//! selection, drag with snapping and guides (Alt moves freely), resize
//! handles and keyboard nudges. Locked widgets do not move (EDIT-08). The
//! layer changes rectangles locally and reports every finished gesture as a
//! [`HudEvent`], so the owner can persist it as one undo step.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Pixels, Point, Render, SharedString, Styled, TestSupportExt as _, Window,
    actions, div, px,
};
use slipstream_config::{LogicalRect, WidgetInstance};
use slipstream_model::RaceSnapshot;

use crate::editor::{
    self, Align, Axis, Guide, GuideAxis, GuideKind, Handle, NUDGE, NUDGE_LARGE, bounding_box,
    snap_move,
};
use crate::palette::HudPalette;
use crate::visibility::is_visible;
use crate::widget::{PresentEnv, WidgetView};

actions!(
    hud_editor,
    [
        NudgeLeft,
        NudgeRight,
        NudgeUp,
        NudgeDown,
        NudgeLeftLarge,
        NudgeRightLarge,
        NudgeUpLarge,
        NudgeDownLarge,
        ClearSelection,
        SelectAll,
        DeleteSelection,
        ToggleLock,
        Undo,
        Redo,
    ]
);

/// Key context of the layer in edit mode.
pub const CONTEXT: &str = "HudEditor";

/// Size of a resize handle, in screen pixels.
const HANDLE: f32 = 8.0;

/// Platform shortcuts: Cmd on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
mod keys {
    pub const SELECT_ALL: &str = "cmd-a";
    pub const LOCK: &str = "cmd-l";
    pub const UNDO: &str = "cmd-z";
    pub const REDO: &str = "cmd-y";
    pub const REDO_ALT: &str = "cmd-shift-z";
}
#[cfg(not(target_os = "macos"))]
mod keys {
    pub const SELECT_ALL: &str = "ctrl-a";
    pub const LOCK: &str = "ctrl-l";
    pub const UNDO: &str = "ctrl-z";
    pub const REDO: &str = "ctrl-y";
    pub const REDO_ALT: &str = "ctrl-shift-z";
}

/// Binds the editor's keys (EDIT-09).
pub fn init(cx: &mut App) {
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("left", NudgeLeft, ctx),
        KeyBinding::new("right", NudgeRight, ctx),
        KeyBinding::new("up", NudgeUp, ctx),
        KeyBinding::new("down", NudgeDown, ctx),
        KeyBinding::new("shift-left", NudgeLeftLarge, ctx),
        KeyBinding::new("shift-right", NudgeRightLarge, ctx),
        KeyBinding::new("shift-up", NudgeUpLarge, ctx),
        KeyBinding::new("shift-down", NudgeDownLarge, ctx),
        KeyBinding::new("escape", ClearSelection, ctx),
        KeyBinding::new(keys::SELECT_ALL, SelectAll, ctx),
        KeyBinding::new("delete", DeleteSelection, ctx),
        KeyBinding::new(keys::LOCK, ToggleLock, ctx),
        KeyBinding::new(keys::UNDO, Undo, ctx),
        KeyBinding::new(keys::REDO, Redo, ctx),
        KeyBinding::new(keys::REDO_ALT, Redo, ctx),
    ]);
}

/// What the editor did, for the owner to persist.
#[derive(Debug, Clone, PartialEq)]
pub enum HudEvent {
    /// Widgets moved or resized by one gesture: their new rectangles.
    Moved(Vec<(String, LogicalRect)>),
    /// The selection changed.
    SelectionChanged(Vec<String>),
    /// The user asked to delete these widgets.
    Delete(Vec<String>),
    /// These widgets were locked or unlocked.
    LockChanged(Vec<(String, bool)>),
    /// Undo or redo the last layout change.
    Undo,
    Redo,
    /// A widget was double-clicked: open its settings.
    Inspect(String),
}

struct Placed {
    instance: WidgetInstance,
    view: Entity<WidgetView>,
    visible: bool,
}

#[derive(Clone, Copy)]
enum DragMode {
    Move,
    Resize(Handle),
}

struct Drag {
    mode: DragMode,
    start: Point<Pixels>,
    /// Index into `placed` and the rectangle at the start of the gesture.
    origins: Vec<(usize, LogicalRect)>,
    moved: bool,
}

/// All widgets on one monitor, and the layout editor.
pub struct HudLayer {
    placed: Vec<Placed>,
    env: PresentEnv,
    /// The monitor's logical size.
    screen: (f64, f64),
    /// Preview scale: 1.0 on the overlay, smaller in the gallery.
    zoom: f32,
    editing: bool,
    selection: Vec<String>,
    drag: Option<Drag>,
    guides: Vec<Guide>,
    snapshot: Option<Arc<RaceSnapshot>>,
    hide_in_garage: bool,
    focus: FocusHandle,
}

impl EventEmitter<HudEvent> for HudLayer {}

impl Focusable for HudLayer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HudLayer {
    /// A layer for a monitor of logical size `screen`.
    pub fn new(
        instances: Vec<WidgetInstance>,
        env: PresentEnv,
        screen: (f64, f64),
        cx: &mut Context<Self>,
    ) -> Self {
        let mut layer = Self {
            placed: Vec::new(),
            env,
            screen,
            zoom: 1.0,
            editing: false,
            selection: Vec::new(),
            drag: None,
            guides: Vec::new(),
            snapshot: None,
            hide_in_garage: true,
            focus: cx.focus_handle(),
        };
        layer.set_instances(instances, cx);
        layer
    }

    /// The placed widgets, in paint order.
    pub fn instances(&self) -> impl Iterator<Item = &WidgetInstance> {
        self.placed.iter().map(|p| &p.instance)
    }

    /// The widget host for `id`, for the settings inspector.
    #[must_use]
    pub fn view(&self, id: &str) -> Option<&Entity<WidgetView>> {
        self.placed
            .iter()
            .find(|p| p.instance.id == id)
            .map(|p| &p.view)
    }

    /// Selected widget ids.
    #[must_use]
    pub fn selection(&self) -> &[String] {
        &self.selection
    }

    /// Whether the layer is in edit mode.
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// Replaces the placed widgets, keeping the host of every id that stays
    /// so caches and rates survive an edit.
    pub fn set_instances(&mut self, instances: Vec<WidgetInstance>, cx: &mut Context<Self>) {
        let mut old: HashMap<String, Entity<WidgetView>> = self
            .placed
            .drain(..)
            .map(|p| (p.instance.id.clone(), p.view))
            .collect();
        let zoom = self.zoom;
        for instance in instances {
            let view = match old.remove(&instance.id) {
                Some(view) => {
                    view.update(cx, |view, cx| {
                        let mut current = view.instance().clone();
                        current.rect = instance.rect;
                        if current != instance {
                            view.set_instance(instance.clone(), cx);
                        }
                    });
                    view
                }
                None => {
                    let env = self.env.clone();
                    let created = instance.clone();
                    cx.new(|cx| {
                        let mut view = WidgetView::new(created, env);
                        view.set_zoom(zoom, cx);
                        view
                    })
                }
            };
            self.placed.push(Placed {
                instance,
                view,
                visible: false,
            });
        }
        self.selection
            .retain(|id| self.placed.iter().any(|p| &p.instance.id == id));
        self.drag = None;
        self.guides.clear();
        self.refresh(cx);
        cx.notify();
    }

    /// Replaces units, friends and DDU definitions for every widget.
    pub fn set_env(&mut self, env: PresentEnv, cx: &mut Context<Self>) {
        for placed in &self.placed {
            let env = env.clone();
            placed.view.update(cx, |view, _| view.set_env(env));
        }
        self.env = env;
        self.refresh(cx);
    }

    /// Whether "on track" widgets hide in the garage (General settings).
    pub fn set_hide_in_garage(&mut self, hide: bool, cx: &mut Context<Self>) {
        if hide != self.hide_in_garage {
            self.hide_in_garage = hide;
            self.refresh(cx);
            cx.notify();
        }
    }

    /// Sets the monitor's logical size.
    pub fn set_screen(&mut self, screen: (f64, f64), cx: &mut Context<Self>) {
        self.screen = screen;
        cx.notify();
    }

    /// Sets the preview scale.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = if zoom.is_finite() {
            zoom.clamp(0.1, 4.0)
        } else {
            1.0
        };
        for placed in &self.placed {
            placed
                .view
                .update(cx, |view, cx| view.set_zoom(self.zoom, cx));
        }
        cx.notify();
    }

    /// Enters or leaves edit mode. Leaving it clears the selection.
    pub fn set_editing(&mut self, editing: bool, window: &mut Window, cx: &mut Context<Self>) {
        if editing == self.editing {
            return;
        }
        self.editing = editing;
        self.drag = None;
        self.guides.clear();
        if editing {
            window.focus(&self.focus, cx);
        } else if !self.selection.is_empty() {
            self.selection.clear();
            cx.emit(HudEvent::SelectionChanged(Vec::new()));
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Offers a snapshot to every visible widget.
    pub fn push_snapshot(
        &mut self,
        snapshot: Arc<RaceSnapshot>,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for placed in &mut self.placed {
            let visible = is_visible(
                &placed.instance,
                &snapshot,
                self.editing,
                self.hide_in_garage,
            );
            changed |= visible != placed.visible;
            placed.visible = visible;
            if visible {
                placed
                    .view
                    .update(cx, |view, cx| view.push_snapshot(&snapshot, now, cx));
            }
        }
        self.snapshot = Some(snapshot);
        if changed {
            cx.notify();
        }
    }

    /// Re-applies visibility and the last snapshot after a change.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let snapshot = self
            .snapshot
            .clone()
            .unwrap_or_else(|| Arc::new(RaceSnapshot::default()));
        let now = Instant::now();
        for placed in &mut self.placed {
            placed.visible = is_visible(
                &placed.instance,
                &snapshot,
                self.editing,
                self.hide_in_garage,
            );
            if placed.visible {
                placed
                    .view
                    .update(cx, |view, cx| view.push_snapshot(&snapshot, now, cx));
            }
        }
    }

    fn is_selected(&self, id: &str) -> bool {
        self.selection.iter().any(|s| s == id)
    }

    fn set_selection(&mut self, selection: Vec<String>, cx: &mut Context<Self>) {
        if selection != self.selection {
            self.selection = selection;
            cx.emit(HudEvent::SelectionChanged(self.selection.clone()));
            cx.notify();
        }
    }

    /// Indexes and rectangles of the selected widgets that may move.
    fn movable_selection(&self) -> Vec<(usize, LogicalRect)> {
        self.placed
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.instance.locked && self.is_selected(&p.instance.id))
            .map(|(ix, p)| (ix, p.instance.rect))
            .collect()
    }

    fn begin(
        &mut self,
        ix: usize,
        mode: DragMode,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        let Some(placed) = self.placed.get(ix) else {
            return;
        };
        let id = placed.instance.id.clone();
        let (locked, rect) = (placed.instance.locked, placed.instance.rect);
        if event.click_count >= 2 {
            cx.emit(HudEvent::Inspect(id));
            return;
        }
        let additive = event.modifiers.shift || event.modifiers.control;
        if additive {
            let mut selection = self.selection.clone();
            if let Some(at) = selection.iter().position(|s| *s == id) {
                selection.remove(at);
            } else {
                selection.push(id);
            }
            self.set_selection(selection, cx);
            return;
        }
        if !self.is_selected(&id) {
            self.set_selection(vec![id], cx);
        }
        let origins = match mode {
            DragMode::Move => self.movable_selection(),
            DragMode::Resize(_) if locked => Vec::new(),
            DragMode::Resize(_) => vec![(ix, rect)],
        };
        if !origins.is_empty() {
            self.drag = Some(Drag {
                mode,
                start: event.position,
                origins,
                moved: false,
            });
        }
        cx.notify();
    }

    fn background_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if !event.modifiers.shift {
            self.set_selection(Vec::new(), cx);
        }
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = Some(drag);
            self.end_drag(cx);
            return;
        }
        let zoom = f64::from(self.zoom);
        let dx = f64::from(event.position.x - drag.start.x) / zoom;
        let dy = f64::from(event.position.y - drag.start.y) / zoom;
        let snap = !event.modifiers.alt;
        match drag.mode {
            DragMode::Move => {
                let start: Vec<LogicalRect> = drag.origins.iter().map(|(_, r)| *r).collect();
                let Some(group) = bounding_box(&start) else {
                    self.drag = Some(drag);
                    return;
                };
                let moving: Vec<usize> = drag.origins.iter().map(|(ix, _)| *ix).collect();
                let others: Vec<LogicalRect> = self
                    .placed
                    .iter()
                    .enumerate()
                    .filter(|(ix, p)| p.visible && !moving.contains(ix))
                    .map(|(_, p)| p.instance.rect)
                    .collect();
                let moved = LogicalRect::new(group.x + dx, group.y + dy, group.width, group.height);
                let snapped = snap_move(moved, &others, self.screen, snap);
                let max_x = (self.screen.0 - group.width).max(0.0);
                let max_y = (self.screen.1 - group.height).max(0.0);
                let ox = snapped.rect.x.clamp(0.0, max_x) - group.x;
                let oy = snapped.rect.y.clamp(0.0, max_y) - group.y;
                for (ix, rect) in &drag.origins {
                    if let Some(placed) = self.placed.get_mut(*ix) {
                        placed.instance.rect =
                            LogicalRect::new(rect.x + ox, rect.y + oy, rect.width, rect.height);
                    }
                }
                self.guides = snapped.guides;
            }
            DragMode::Resize(handle) => {
                for (ix, rect) in &drag.origins {
                    if let Some(placed) = self.placed.get_mut(*ix) {
                        placed.instance.rect = editor::resize(*rect, handle, dx, dy, snap);
                    }
                }
            }
        }
        drag.moved = true;
        self.drag = Some(drag);
        cx.notify();
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        self.guides.clear();
        if drag.moved {
            let moved = drag
                .origins
                .iter()
                .filter_map(|(ix, _)| self.placed.get(*ix))
                .map(|p| (p.instance.id.clone(), p.instance.rect))
                .collect();
            cx.emit(HudEvent::Moved(moved));
        }
        cx.notify();
    }

    fn nudge(&mut self, dx: f64, dy: f64, cx: &mut Context<Self>) {
        let targets = self.movable_selection();
        if targets.is_empty() {
            return;
        }
        let mut moved = Vec::with_capacity(targets.len());
        for (ix, rect) in targets {
            if let Some(placed) = self.placed.get_mut(ix) {
                placed.instance.rect = editor::nudge(rect, dx, dy);
                moved.push((placed.instance.id.clone(), placed.instance.rect));
            }
        }
        cx.emit(HudEvent::Moved(moved));
        cx.notify();
    }

    /// Locks the selection, or unlocks it when every selected widget is locked
    /// (EDIT-08).
    pub fn toggle_lock(&mut self, cx: &mut Context<Self>) {
        let mut changed = Vec::new();
        let lock = self
            .placed
            .iter()
            .filter(|p| self.is_selected(&p.instance.id))
            .any(|p| !p.instance.locked);
        let selection = self.selection.clone();
        for placed in &mut self.placed {
            if selection.contains(&placed.instance.id) && placed.instance.locked != lock {
                placed.instance.locked = lock;
                changed.push((placed.instance.id.clone(), lock));
            }
        }
        if !changed.is_empty() {
            cx.emit(HudEvent::LockChanged(changed));
            cx.notify();
        }
    }

    /// Aligns the movable selection (EDIT-07) as one gesture.
    pub fn align_selection(&mut self, how: Align, cx: &mut Context<Self>) {
        let targets = self.movable_selection();
        let rects: Vec<LogicalRect> = targets.iter().map(|(_, r)| *r).collect();
        self.apply_rects(&targets, &editor::align(&rects, how), cx);
    }

    /// Spaces the movable selection evenly (EDIT-07) as one gesture.
    pub fn distribute_selection(&mut self, axis: Axis, cx: &mut Context<Self>) {
        let targets = self.movable_selection();
        let rects: Vec<LogicalRect> = targets.iter().map(|(_, r)| *r).collect();
        self.apply_rects(&targets, &editor::distribute(&rects, axis), cx);
    }

    /// Asks the owner to delete the selection.
    pub fn delete_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selection.is_empty() {
            cx.emit(HudEvent::Delete(self.selection.clone()));
        }
    }

    /// Selects exactly `ids`.
    pub fn select(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        self.set_selection(ids, cx);
    }

    fn apply_rects(
        &mut self,
        targets: &[(usize, LogicalRect)],
        rects: &[LogicalRect],
        cx: &mut Context<Self>,
    ) {
        let mut moved = Vec::new();
        for ((ix, before), after) in targets.iter().zip(rects) {
            if before == after {
                continue;
            }
            if let Some(placed) = self.placed.get_mut(*ix) {
                placed.instance.rect = *after;
                moved.push((placed.instance.id.clone(), *after));
            }
        }
        if !moved.is_empty() {
            cx.emit(HudEvent::Moved(moved));
            cx.notify();
        }
    }

    fn frame(
        &self,
        ix: usize,
        placed: &Placed,
        palette: &HudPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.is_selected(&placed.instance.id);
        let locked = placed.instance.locked;
        let colour = if selected {
            palette.accent
        } else {
            palette.border
        };
        let label = if locked {
            format!("{} · Locked", placed.instance.kind.display_name())
        } else {
            placed.instance.kind.display_name().to_owned()
        };
        let show_handles = selected && !locked && self.selection.len() == 1;
        let w = placed.instance.rect.width as f32 * self.zoom;
        let h = placed.instance.rect.height as f32 * self.zoom;

        let mut frame = div()
            .id(SharedString::from(format!(
                "hud-frame-{}",
                placed.instance.id
            )))
            .absolute()
            .inset_0()
            .border_1()
            .when(selected, |d| d.border_2())
            .border_color(colour)
            .when(!locked, |d| d.cursor_move())
            .when(locked, |d| d.cursor_not_allowed())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.begin(ix, DragMode::Move, event, window, cx);
                }),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .px_1()
                    .text_xs()
                    .bg(colour)
                    .text_color(if selected {
                        palette.player_foreground
                    } else {
                        palette.foreground
                    })
                    .child(label),
            );
        if show_handles {
            for handle in Handle::ALL {
                let (fx, fy) = anchor(handle);
                let el = div()
                    .id(handle_id(handle))
                    .absolute()
                    .left(px(fx * w - HANDLE / 2.0))
                    .top(px(fy * h - HANDLE / 2.0))
                    .size(px(HANDLE))
                    .bg(palette.surface)
                    .border_1()
                    .border_color(palette.accent)
                    .map(|d| match handle {
                        Handle::Left | Handle::Right => d.cursor_ew_resize(),
                        Handle::Top | Handle::Bottom => d.cursor_ns_resize(),
                        Handle::TopLeft | Handle::BottomRight => d.cursor_nwse_resize(),
                        Handle::TopRight | Handle::BottomLeft => d.cursor_nesw_resize(),
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.begin(ix, DragMode::Resize(handle), event, window, cx);
                        }),
                    )
                    .test_support();
                frame = frame.child(el);
            }
        }
        frame.test_support()
    }

    fn guide(&self, guide: &Guide, palette: &HudPalette) -> impl IntoElement {
        let colour: Hsla = match guide.kind {
            GuideKind::ScreenCentre => palette.info,
            GuideKind::ScreenEdge | GuideKind::Widget => palette.accent,
        };
        let at = px(guide.position as f32 * self.zoom);
        let line = div().absolute().bg(colour);
        match guide.axis {
            GuideAxis::Vertical => line.left(at).top_0().bottom_0().w(px(1.0)),
            GuideAxis::Horizontal => line.top(at).left_0().right_0().h(px(1.0)),
        }
    }
}

/// Stable element id of a resize handle.
fn handle_id(handle: Handle) -> &'static str {
    match handle {
        Handle::Left => "hud-handle-left",
        Handle::Right => "hud-handle-right",
        Handle::Top => "hud-handle-top",
        Handle::Bottom => "hud-handle-bottom",
        Handle::TopLeft => "hud-handle-top-left",
        Handle::TopRight => "hud-handle-top-right",
        Handle::BottomLeft => "hud-handle-bottom-left",
        Handle::BottomRight => "hud-handle-bottom-right",
    }
}

/// Where a handle sits, as fractions of the frame.
fn anchor(handle: Handle) -> (f32, f32) {
    match handle {
        Handle::Left => (0.0, 0.5),
        Handle::Right => (1.0, 0.5),
        Handle::Top => (0.5, 0.0),
        Handle::Bottom => (0.5, 1.0),
        Handle::TopLeft => (0.0, 0.0),
        Handle::TopRight => (1.0, 0.0),
        Handle::BottomLeft => (0.0, 1.0),
        Handle::BottomRight => (1.0, 1.0),
    }
}

impl Render for HudLayer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.try_global::<HudPalette>().copied().unwrap_or_default();
        let zoom = self.zoom;
        let editing = self.editing;

        let mut root = div()
            .id("hud-layer")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .when(editing, |d| {
                d.key_context(CONTEXT)
                    .on_action(
                        cx.listener(|this, _: &NudgeLeft, _, cx| this.nudge(-NUDGE, 0.0, cx)),
                    )
                    .on_action(
                        cx.listener(|this, _: &NudgeRight, _, cx| this.nudge(NUDGE, 0.0, cx)),
                    )
                    .on_action(cx.listener(|this, _: &NudgeUp, _, cx| this.nudge(0.0, -NUDGE, cx)))
                    .on_action(cx.listener(|this, _: &NudgeDown, _, cx| this.nudge(0.0, NUDGE, cx)))
                    .on_action(cx.listener(|this, _: &NudgeLeftLarge, _, cx| {
                        this.nudge(-NUDGE_LARGE, 0.0, cx);
                    }))
                    .on_action(cx.listener(|this, _: &NudgeRightLarge, _, cx| {
                        this.nudge(NUDGE_LARGE, 0.0, cx);
                    }))
                    .on_action(cx.listener(|this, _: &NudgeUpLarge, _, cx| {
                        this.nudge(0.0, -NUDGE_LARGE, cx);
                    }))
                    .on_action(cx.listener(|this, _: &NudgeDownLarge, _, cx| {
                        this.nudge(0.0, NUDGE_LARGE, cx);
                    }))
                    .on_action(cx.listener(|this, _: &ClearSelection, _, cx| {
                        this.set_selection(Vec::new(), cx);
                    }))
                    .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                        let all = this
                            .placed
                            .iter()
                            .filter(|p| p.visible)
                            .map(|p| p.instance.id.clone())
                            .collect();
                        this.set_selection(all, cx);
                    }))
                    .on_action(cx.listener(|this, _: &DeleteSelection, _, cx| {
                        this.delete_selection(cx);
                    }))
                    .on_action(cx.listener(|this, _: &ToggleLock, _, cx| this.toggle_lock(cx)))
                    .on_action(cx.listener(|_, _: &Undo, _, cx| cx.emit(HudEvent::Undo)))
                    .on_action(cx.listener(|_, _: &Redo, _, cx| cx.emit(HudEvent::Redo)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.background_down(event, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(Self::drag_to))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.end_drag(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.end_drag(cx)),
                    )
            });

        for (ix, placed) in self.placed.iter().enumerate() {
            if !placed.visible {
                continue;
            }
            let rect = placed.instance.rect;
            let slot = div()
                .absolute()
                .left(px(rect.x as f32 * zoom))
                .top(px(rect.y as f32 * zoom))
                .w(px(rect.width as f32 * zoom))
                .h(px(rect.height as f32 * zoom))
                .child(placed.view.clone())
                .when(editing, |d| d.child(self.frame(ix, placed, &palette, cx)));
            root = root.child(slot);
        }
        for guide in &self.guides {
            root = root.child(self.guide(guide, &palette));
        }
        root
    }
}
