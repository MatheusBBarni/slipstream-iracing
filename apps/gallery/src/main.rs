//! Widget gallery: every widget and every preset profile, rendered live from
//! the deterministic mock sim (the Storybook equivalent, CLAUDE.md).
//!
//! Run with `cargo run -p gallery`. The sidebar switches pages; "Edit layout"
//! turns on the layout editor so drag, snap, resize and nudge can be tried
//! without iRacing. Nothing is saved.

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Selectable as _, Sizable as _, ThemeMode, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription, TaskExt as _,
    Window, WindowBounds, WindowOptions, div, px, size,
};
use slipstream_config::{
    LogicalRect, MonitorKey, Profile, Theme, Units, WidgetInstance, WidgetKind,
};
use slipstream_telemetry::service::{ServiceOptions, TelemetryService};
use slipstream_telemetry::source::SourceRequest;
use slipstream_widgets::widgets::ddu::DduLibrary;
use slipstream_widgets::{HudEvent, HudLayer, HudPalette, PresentEnv, model_units};

/// The logical monitor every page is laid out on.
const SCREEN: (f64, f64) = (1920.0, 1080.0);
/// Preview scale of the stage.
const ZOOM: f32 = 0.5;
/// Gap between widgets on the "All widgets" page.
const GAP: f64 = 24.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    All,
    Preset(usize),
}

struct Gallery {
    page: Page,
    presets: Vec<Profile>,
    layer: Entity<HudLayer>,
    /// Logical size of the current page.
    screen: (f64, f64),
    editing: bool,
    last_event: Option<SharedString>,
    /// Keeps the mock sim running while the window is open.
    _service: Option<TelemetryService>,
    _subscription: Subscription,
}

/// Every widget kind with its default size, packed in rows, and the height
/// the rows need.
fn all_widgets(monitor: &MonitorKey) -> (Vec<WidgetInstance>, f64) {
    let mut out = Vec::new();
    let (mut x, mut y, mut row_height) = (GAP, GAP, 0.0_f64);
    for (ix, kind) in WidgetKind::ALL.into_iter().enumerate() {
        let (w, h) = kind.default_size();
        if x + w > SCREEN.0 - GAP {
            x = GAP;
            y += row_height + GAP;
            row_height = 0.0;
        }
        let mut instance = WidgetInstance::new(
            format!("gallery-{ix}"),
            kind,
            monitor.clone(),
            LogicalRect::new(x, y, w, h),
        );
        // The gallery shows everything, the garage cover included.
        instance.visibility.mode = slipstream_config::VisibilityMode::Always;
        out.push(instance);
        x += w + GAP;
        row_height = row_height.max(h);
    }
    (out, (y + row_height + GAP).max(SCREEN.1))
}

fn env_for(ddus: &[toml::Table]) -> PresentEnv {
    let (library, skipped) = DduLibrary::from_tables(ddus);
    if skipped > 0 {
        tracing::warn!(skipped, "DDU definitions could not be read");
    }
    PresentEnv::new(model_units(&Units::default())).with_ddus(Arc::new(library))
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let monitor = MonitorKey::new("gallery", SCREEN.0 as u32, SCREEN.1 as u32);
        let presets = Profile::presets(&monitor);
        let (instances, height) = all_widgets(&monitor);
        let screen = (SCREEN.0, height);
        let layer = cx.new(|cx| {
            let mut layer = HudLayer::new(instances, env_for(&[]), screen, cx);
            layer.set_zoom(ZOOM, cx);
            layer
        });
        let subscription = cx.subscribe(&layer, |this, _, event: &HudEvent, cx| {
            this.last_event = Some(describe(event).into());
            cx.notify();
        });

        let service = TelemetryService::spawn(ServiceOptions {
            source: SourceRequest::Mock,
            ..ServiceOptions::default()
        });
        let mut note = None;
        match &service {
            Ok(service) => {
                let mut snapshots = service.snapshots();
                let pump = layer.downgrade();
                cx.spawn_in(window, async move |_, cx| {
                    while snapshots.changed().await.is_ok() {
                        let snapshot = Arc::clone(&snapshots.borrow_and_update());
                        let pushed = pump.update(cx, |layer, cx| {
                            layer.push_snapshot(snapshot, Instant::now(), cx);
                        });
                        if pushed.is_err() {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(error) => {
                tracing::error!(%error, "could not start the mock sim");
                note = Some("Mock sim did not start; showing the layout only".into());
            }
        }

        Self {
            page: Page::All,
            presets,
            layer,
            screen,
            editing: false,
            last_event: note,
            _service: service.ok(),
            _subscription: subscription,
        }
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        if page == self.page {
            return;
        }
        self.page = page;
        let monitor = MonitorKey::new("gallery", SCREEN.0 as u32, SCREEN.1 as u32);
        let (instances, env, screen) = match page {
            Page::All => {
                let (instances, height) = all_widgets(&monitor);
                (instances, env_for(&[]), (SCREEN.0, height))
            }
            Page::Preset(ix) => match self.presets.get(ix) {
                Some(profile) => (profile.widgets.clone(), env_for(&profile.ddus), SCREEN),
                None => return,
            },
        };
        self.screen = screen;
        self.layer.update(cx, |layer, cx| {
            layer.set_screen(screen, cx);
            layer.set_env(env, cx);
            layer.set_instances(instances, cx);
        });
        self.last_event = None;
        cx.notify();
    }

    fn toggle_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = !self.editing;
        let editing = self.editing;
        self.layer
            .update(cx, |layer, cx| layer.set_editing(editing, window, cx));
        cx.notify();
    }

    fn page_button(
        &self,
        id: &'static str,
        label: SharedString,
        page: Page,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .w_full()
            .label(label)
            .selected(self.page == page)
            .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
    }
}

fn describe(event: &HudEvent) -> String {
    match event {
        HudEvent::Moved(rects) => format!("Moved {} widget(s)", rects.len()),
        HudEvent::SelectionChanged(ids) => format!("{} selected", ids.len()),
        HudEvent::Delete(ids) => {
            format!("Delete {} widget(s) (not saved in the gallery)", ids.len())
        }
        HudEvent::LockChanged(ids) => format!("Lock changed on {} widget(s)", ids.len()),
        HudEvent::Undo => "Undo (not saved in the gallery)".into(),
        HudEvent::Redo => "Redo (not saved in the gallery)".into(),
        HudEvent::Inspect(_) => "Open settings (in the app)".into(),
    }
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut pages = v_flex().gap_1().child(self.page_button(
            "page-all",
            "All widgets".into(),
            Page::All,
            cx,
        ));
        let names: Vec<SharedString> = self.presets.iter().map(|p| p.name.clone().into()).collect();
        for (ix, name) in names.into_iter().enumerate() {
            let id: &'static str = match ix {
                0 => "page-preset-0",
                1 => "page-preset-1",
                _ => "page-preset-2",
            };
            pages = pages.child(self.page_button(id, name, Page::Preset(ix), cx));
        }

        let sidebar = v_flex()
            .w(gpui_kit::rems(14.))
            .h_full()
            .flex_none()
            .p_3()
            .gap_3()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Pages"),
            )
            .child(pages)
            .child(div().flex_1())
            .child(
                Button::new("toggle-edit")
                    .small()
                    .w_full()
                    .when_edit(self.editing)
                    .label(if self.editing {
                        "Done editing"
                    } else {
                        "Edit layout"
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_editing(window, cx))),
            )
            .child(
                div().text_xs().text_color(theme.muted_foreground).child(
                    self.last_event
                        .clone()
                        .unwrap_or_else(|| "Mock sim, shown at 50%".into()),
                ),
            );

        let stage = div()
            .w(px(self.screen.0 as f32 * ZOOM))
            .h(px(self.screen.1 as f32 * ZOOM))
            .flex_none()
            // A neutral track-like backdrop so the translucent widgets read as
            // they would over the sim.
            .bg(gpui_kit::hsla(0.58, 0.08, 0.22, 1.0))
            .border_1()
            .border_color(theme.border)
            .child(self.layer.clone());

        h_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(sidebar)
            .child(
                div()
                    .id("stage-scroll")
                    .flex_1()
                    .h_full()
                    .p_4()
                    .overflow_y_scroll()
                    .child(stage),
            )
    }
}

/// `primary` while editing, so the active mode is visible on the button too.
trait EditButton {
    fn when_edit(self, editing: bool) -> Self;
}

impl EditButton for Button {
    fn when_edit(self, editing: bool) -> Self {
        if editing {
            self.primary()
        } else {
            self.outline()
        }
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            slipstream_widgets::hud::init(cx);
            gpui_kit::component::Theme::change(ThemeMode::Dark, None, cx);
            cx.set_global(HudPalette::from_theme(&Theme::default()));

            let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..WindowOptions::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Gallery::new(window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
