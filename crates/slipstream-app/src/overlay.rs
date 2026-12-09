//! One transparent canvas per monitor (PLAT-10): the HUD layer, and in edit
//! mode a dimmed backdrop, the editor toolbar and the widget library
//! (PLAT-12, EDIT-03, EDIT-07).

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::Root;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    Task, Window, WindowOptions, div, px, transparent_black,
};
use slipstream_config::{MonitorKey, WidgetInstance, WidgetKind};
use slipstream_widgets::editor::{Align, Axis};
use slipstream_widgets::{HudEvent, HudLayer, HudPalette, PresentEnv};

use crate::controller::{controller, with_controller};

/// Opens a window like [`gpui_kit::open_window`], but with nothing painted
/// behind the view. GPUI Kit's root fills every window with the theme
/// background, which turned the whole overlay canvas into an opaque dark
/// sheet over the desktop; the canvas and a transparent stream canvas must
/// show what is behind them (PLAT-10, STR-02).
pub fn open_see_through_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<anyhow::Result<(AnyWindowHandle, Entity<V>)>> {
    let built = Rc::new(RefCell::new(None));
    let window = cx.open_window(options, {
        let built = built.clone();
        move |window, cx| {
            let view = build(window, cx);
            *built.borrow_mut() = Some(view.clone());
            // `Root` applies its own style after the theme's, so this wins.
            cx.new(|cx| Root::new(view, window, cx).bg(transparent_black()))
        }
    });
    cx.spawn(async move |_| {
        let window = window.await?;
        let view = built
            .borrow_mut()
            .take()
            .ok_or_else(|| anyhow::anyhow!("the window opened without its view"))?;
        Ok((window.into(), view))
    })
}

pub struct OverlayCanvas {
    key: MonitorKey,
    layer: Entity<HudLayer>,
    editing: bool,
    library_open: bool,
    selected: usize,
    _selection: Subscription,
}

impl OverlayCanvas {
    pub fn new(
        key: MonitorKey,
        instances: Vec<WidgetInstance>,
        env: PresentEnv,
        size: (f64, f64),
        hide_in_garage: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let layer = cx.new(|cx| {
            let mut layer = HudLayer::new(instances, env, size, cx);
            layer.set_hide_in_garage(hide_in_garage, cx);
            layer
        });
        let selection = cx.subscribe(&layer, |this, _, event: &HudEvent, cx| {
            if let HudEvent::SelectionChanged(ids) = event {
                this.selected = ids.len();
                cx.notify();
            }
        });
        Self {
            key,
            layer,
            editing: false,
            library_open: false,
            selected: 0,
            _selection: selection,
        }
    }

    pub fn layer(&self) -> &Entity<HudLayer> {
        &self.layer
    }

    pub fn set_editing(&mut self, editing: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = editing;
        if !editing {
            self.library_open = false;
        }
        self.layer
            .update(cx, |layer, cx| layer.set_editing(editing, window, cx));
        if editing {
            // Edit mode takes keyboard input for nudges (PLAT-12).
            window.activate_window();
        }
        cx.notify();
    }

    fn align(&mut self, how: Align, cx: &mut Context<Self>) {
        self.layer
            .update(cx, |layer, cx| layer.align_selection(how, cx));
    }

    fn distribute(&mut self, axis: Axis, cx: &mut Context<Self>) {
        self.layer
            .update(cx, |layer, cx| layer.distribute_selection(axis, cx));
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (can_undo, can_redo) = controller(cx)
            .map(|c| {
                let c = c.read(cx);
                (c.can_undo(), c.can_redo())
            })
            .unwrap_or_default();
        let selected = self.selected;
        let tool =
            |id: &'static str, label: &'static str| Button::new(id).ghost().small().label(label);

        let mut bar = h_flex()
            .id("edit-toolbar")
            .gap_1()
            .p_1()
            .rounded(theme.radius)
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .child(
                div()
                    .px_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Edit layout"),
            )
            .child(
                Button::new("toggle-library")
                    .small()
                    .outline()
                    .label("Add widget")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.library_open = !this.library_open;
                        cx.notify();
                    })),
            );
        if selected >= 2 {
            bar = bar
                .child(
                    tool("align-left", "Align left")
                        .on_click(cx.listener(|this, _, _, cx| this.align(Align::Left, cx))),
                )
                .child(tool("align-centre", "Centre").on_click(
                    cx.listener(|this, _, _, cx| this.align(Align::CentreHorizontal, cx)),
                ))
                .child(
                    tool("align-right", "Align right")
                        .on_click(cx.listener(|this, _, _, cx| this.align(Align::Right, cx))),
                )
                .child(
                    tool("align-top", "Align top")
                        .on_click(cx.listener(|this, _, _, cx| this.align(Align::Top, cx))),
                )
                .child(
                    tool("align-middle", "Middle").on_click(
                        cx.listener(|this, _, _, cx| this.align(Align::CentreVertical, cx)),
                    ),
                )
                .child(
                    tool("align-bottom", "Align bottom")
                        .on_click(cx.listener(|this, _, _, cx| this.align(Align::Bottom, cx))),
                )
                .child(
                    tool("distribute-h", "Space across")
                        .disabled(selected < 3)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.distribute(Axis::Horizontal, cx)),
                        ),
                )
                .child(
                    tool("distribute-v", "Space down")
                        .disabled(selected < 3)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.distribute(Axis::Vertical, cx)),
                        ),
                );
        }
        if selected >= 1 {
            bar = bar
                .child(
                    tool("lock", "Lock or unlock").on_click(cx.listener(|this, _, _, cx| {
                        this.layer.update(cx, |layer, cx| layer.toggle_lock(cx));
                    })),
                )
                .child(
                    Button::new("delete")
                        .ghost()
                        .small()
                        .danger()
                        .label("Delete")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.layer
                                .update(cx, |layer, cx| layer.delete_selection(cx));
                        })),
                );
        }
        bar.child(
            tool("undo", "Undo")
                .disabled(!can_undo)
                .on_click(|_, _, cx| with_controller(cx, |c, cx| c.undo(cx))),
        )
        .child(
            tool("redo", "Redo")
                .disabled(!can_redo)
                .on_click(|_, _, cx| with_controller(cx, |c, cx| c.redo(cx))),
        )
        .child(tool("open-settings", "Settings").on_click(|_, _, cx| {
            with_controller(cx, |_, cx| crate::settings::open(cx));
        }))
        .child(
            Button::new("done-editing")
                .small()
                .primary()
                .label("Done")
                .on_click(|_, _, cx| with_controller(cx, |c, cx| c.set_editing(false, cx))),
        )
    }

    fn library(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut list = v_flex().gap_1();
        for kind in WidgetKind::ALL {
            let key = self.key.clone();
            list = list.child(
                Button::new(SharedString::from(format!("add-{}", kind.key())))
                    .ghost()
                    .small()
                    .w_full()
                    .label(kind.display_name())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.library_open = false;
                        cx.notify();
                        let key = key.clone();
                        with_controller(cx, move |c, cx| c.add_widget(kind, &key, cx));
                    })),
            );
        }
        v_flex()
            .id("widget-library")
            .absolute()
            .top(px(124.))
            .left(px(16.))
            .w(gpui_kit::rems(16.))
            .max_h(gpui_kit::relative(0.8))
            .overflow_y_scroll()
            .p_2()
            .gap_2()
            .rounded(theme.radius)
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Add a widget to this screen"),
            )
            .child(list)
    }
}

impl Render for OverlayCanvas {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.try_global::<HudPalette>().copied().unwrap_or_default();
        div()
            .size_full()
            .relative()
            // A light veil shows that the canvas takes input in edit mode.
            .when(self.editing, |d| d.bg(palette.surface.opacity(0.35)))
            .child(self.layer.clone())
            .when(self.editing, |d| {
                d.child(
                    h_flex()
                        .absolute()
                        .top(px(72.))
                        .left_0()
                        .right_0()
                        .justify_center()
                        .child(self.toolbar(cx)),
                )
            })
            .when(self.editing && self.library_open, |d| {
                d.child(self.library(cx))
            })
    }
}
