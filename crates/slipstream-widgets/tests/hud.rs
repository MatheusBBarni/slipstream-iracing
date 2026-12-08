//! UI integration tests for the layout editor (EDIT-01, EDIT-02, EDIT-08):
//! real pointer and key events against a headless window.

#![expect(
    clippy::expect_used,
    reason = "test helpers fail the test on a broken harness"
)]
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, WindowBounds, WindowOptions, point, px, size,
};
use slipstream_config::{LogicalRect, MonitorKey, WidgetInstance, WidgetKind};
use slipstream_model::format::Units;
use slipstream_widgets::editor::{self, Handle};
use slipstream_widgets::{HudEvent, HudLayer, PresentEnv};

const SCREEN: (f64, f64) = (1280.0, 720.0);

fn widget(id: &str, x: f64, y: f64) -> WidgetInstance {
    WidgetInstance::new(
        id,
        WidgetKind::LapTimer,
        MonitorKey::new("test", 1280, 720),
        LogicalRect::new(x, y, 200.0, 100.0),
    )
}

struct Harness {
    window: AnyWindowHandle,
    layer: Entity<HudLayer>,
    events: Rc<RefCell<Vec<HudEvent>>>,
}

async fn open(cx: &mut TestAppContext, widgets: Vec<WidgetInstance>) -> Harness {
    cx.update(|cx| {
        gpui_kit::init(cx);
        slipstream_widgets::hud::init(cx);
    });
    let (window, layer) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Point::default(),
                        size(px(SCREEN.0 as f32), px(SCREEN.1 as f32)),
                    ))),
                    ..WindowOptions::default()
                },
                cx,
                move |_, cx| {
                    cx.new(|cx| {
                        HudLayer::new(widgets, PresentEnv::new(Units::default()), SCREEN, cx)
                    })
                },
            )
        })
        .await
        .expect("open test window");
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    cx.update(|cx| {
        cx.subscribe(&layer, move |_, event: &HudEvent, _| {
            sink.borrow_mut().push(event.clone());
        })
        .detach();
    });
    cx.update_window(window, |_, window, cx| {
        layer.update(cx, |layer, cx| layer.set_editing(true, window, cx));
        window.render_frame(cx);
    })
    .expect("enter edit mode");
    Harness {
        window,
        layer,
        events,
    }
}

fn rect_of(cx: &mut TestAppContext, layer: &Entity<HudLayer>, id: &str) -> LogicalRect {
    cx.update(|cx| {
        layer
            .read(cx)
            .instances()
            .find(|w| w.id == id)
            .map(|w| w.rect)
            .expect("widget placed")
    })
}

fn moved(events: &RefCell<Vec<HudEvent>>) -> Vec<Vec<(String, LogicalRect)>> {
    events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            HudEvent::Moved(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

/// Drags the element `id` by `(dx, dy)` window pixels in a few steps.
fn drag(h: &Harness, cx: &mut TestAppContext, id: &str, dx: f32, dy: f32) {
    cx.update_window(h.window, |_, window, cx| {
        let start = window.find(id.to_owned()).bounds().center();
        window.pointer_down(start, MouseButton::Left, cx);
        for step in 1..=4 {
            let t = step as f32 / 4.0;
            let at: Point<Pixels> = start + point(px(dx * t), px(dy * t));
            window.pointer_move(at, Some(MouseButton::Left), cx);
        }
        window.pointer_up(start + point(px(dx), px(dy)), MouseButton::Left, cx);
    })
    .expect("drag");
}

#[gpui_kit::test]
async fn dragging_snaps_to_the_grid_and_reports_one_move(cx: &mut TestAppContext) {
    let h = open(
        cx,
        vec![widget("a", 100.0, 100.0), widget("b", 600.0, 100.0)],
    )
    .await;
    drag(&h, cx, "hud-frame-a", 53.0, 21.0);

    let start = LogicalRect::new(100.0, 100.0, 200.0, 100.0);
    let others = [LogicalRect::new(600.0, 100.0, 200.0, 100.0)];
    let expected = editor::snap_move(
        LogicalRect::new(153.0, 121.0, 200.0, 100.0),
        &others,
        SCREEN,
        true,
    )
    .rect;
    assert_ne!(expected, start);
    assert_eq!(rect_of(cx, &h.layer, "a"), expected);
    assert_eq!(moved(&h.events), vec![vec![("a".to_owned(), expected)]]);
    assert!(
        h.events
            .borrow()
            .contains(&HudEvent::SelectionChanged(vec!["a".to_owned()]))
    );
}

#[gpui_kit::test]
async fn dragging_snaps_edges_to_other_widgets(cx: &mut TestAppContext) {
    let h = open(
        cx,
        vec![widget("a", 100.0, 100.0), widget("b", 600.0, 100.0)],
    )
    .await;
    // Right edge 300 -> 597: within the snap distance of b's left edge (600).
    drag(&h, cx, "hud-frame-a", 297.0, 0.0);
    let rect = rect_of(cx, &h.layer, "a");
    assert_eq!(rect.x + rect.width, 600.0);
}

#[gpui_kit::test]
async fn alt_moves_freely(cx: &mut TestAppContext) {
    let h = open(cx, vec![widget("a", 100.0, 100.0)]).await;
    cx.update_window(h.window, |_, window, cx| {
        window.change_modifiers(Modifiers::alt(), cx);
    })
    .expect("hold alt");
    drag(&h, cx, "hud-frame-a", 53.0, 21.0);
    assert_eq!(
        rect_of(cx, &h.layer, "a"),
        LogicalRect::new(153.0, 121.0, 200.0, 100.0)
    );
}

#[gpui_kit::test]
async fn locked_widgets_do_not_move(cx: &mut TestAppContext) {
    let mut locked = widget("a", 100.0, 100.0);
    locked.locked = true;
    let h = open(cx, vec![locked]).await;
    drag(&h, cx, "hud-frame-a", 80.0, 40.0);
    assert_eq!(
        rect_of(cx, &h.layer, "a"),
        LogicalRect::new(100.0, 100.0, 200.0, 100.0)
    );
    assert!(moved(&h.events).is_empty());
    // A locked widget shows no resize handles.
    cx.update_window(h.window, |_, window, _| {
        assert!(window.try_find("hud-handle-bottom-right").is_none());
    })
    .expect("query");
}

#[gpui_kit::test]
async fn arrow_keys_nudge_the_selection(cx: &mut TestAppContext) {
    let h = open(
        cx,
        vec![widget("a", 100.0, 100.0), widget("b", 600.0, 100.0)],
    )
    .await;
    cx.update_window(h.window, |_, window, cx| {
        window.click("hud-frame-a", cx);
        window.press("right", cx);
        window.press("shift-down", cx);
        window.press("escape", cx);
        // Nothing is selected now, so this does nothing.
        window.press("right", cx);
    })
    .expect("keys");
    assert_eq!(
        rect_of(cx, &h.layer, "a"),
        LogicalRect::new(101.0, 110.0, 200.0, 100.0)
    );
    assert_eq!(
        rect_of(cx, &h.layer, "b"),
        LogicalRect::new(600.0, 100.0, 200.0, 100.0)
    );
    assert_eq!(moved(&h.events).len(), 2);
}

#[gpui_kit::test]
async fn the_corner_handle_resizes(cx: &mut TestAppContext) {
    let h = open(cx, vec![widget("a", 100.0, 100.0)]).await;
    cx.update_window(h.window, |_, window, cx| window.click("hud-frame-a", cx))
        .expect("select");
    drag(&h, cx, "hud-handle-bottom-right", 40.0, 20.0);
    let expected = editor::resize(
        LogicalRect::new(100.0, 100.0, 200.0, 100.0),
        Handle::BottomRight,
        40.0,
        20.0,
        true,
    );
    assert_eq!(rect_of(cx, &h.layer, "a"), expected);
}

#[gpui_kit::test]
async fn shift_click_extends_the_selection_and_moves_both(cx: &mut TestAppContext) {
    let h = open(cx, vec![widget("a", 96.0, 96.0), widget("b", 600.0, 400.0)]).await;
    cx.update_window(h.window, |_, window, cx| {
        window.click("hud-frame-a", cx);
        window.click_with_modifiers("hud-frame-b", Modifiers::shift(), cx);
        window.press("right", cx);
    })
    .expect("select both");
    let selection = cx.update(|cx| h.layer.read(cx).selection().to_vec());
    assert_eq!(selection, vec!["a".to_owned(), "b".to_owned()]);
    assert_eq!(rect_of(cx, &h.layer, "a").x, 97.0);
    assert_eq!(rect_of(cx, &h.layer, "b").x, 601.0);
}
