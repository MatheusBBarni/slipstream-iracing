//! Per-widget scale (PLAT-13 scale, NFR-32 font scale).
//!
//! Widget content is laid out with GPUI's rem-based helpers, so scaling a
//! widget means giving its subtree its own rem size. GPUI resolves rems while
//! laying out, which a `RenderOnce` cannot reach, so this element pushes a rem
//! override around its child's layout, prepaint and paint, the same way GPUI's
//! own element tree tests do.

use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};

/// Renders `child` with `rem_size` as its rem.
pub struct RemScope {
    rem_size: Pixels,
    child: AnyElement,
}

/// Wraps `child` so its rem-based sizes resolve against `rem_size`.
pub fn rem_scope(rem_size: Pixels, child: impl IntoElement) -> RemScope {
    RemScope {
        rem_size,
        child: child.into_any_element(),
    }
}

impl Element for RemScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout_id = window.with_rem_size(Some(self.rem_size), |window| {
            self.child.request_layout(window, cx)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem_size), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem_size), |window| {
            self.child.paint(window, cx);
        });
    }
}
