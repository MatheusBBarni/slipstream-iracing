//! The stream canvas (STR-01 to STR-03): a normal window, neither topmost
//! nor click-through, that OBS captures with Window Capture. It shows one
//! profile's layout, which may differ from the driver's screen (STR-02), on a
//! chroma-key colour or a transparent background.
//!
//! A profile places widgets per monitor. The canvas takes the profile's main
//! monitor (the primary if it holds widgets, else the one with the most) and
//! scales that layout uniformly to fit 1920×1080, so the stream shows what
//! the driver sees on that monitor. The Garage Cover (W14) is an ordinary
//! widget, so it appears here whenever the profile places it (STR-03).

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, WindowBackgroundAppearance, div, rgb,
};
use slipstream_config::{
    HexColour, MonitorKey, Profile, StreamBackground, StreamCanvas, WidgetInstance,
};
use slipstream_widgets::{HudLayer, PresentEnv};

/// What the stream canvas shows.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamLayout {
    /// The widgets, in the source monitor's coordinates.
    pub instances: Vec<WidgetInstance>,
    /// Logical size of the source monitor.
    pub screen: (f64, f64),
    /// Uniform scale from the source monitor to the canvas.
    pub zoom: f32,
}

/// The monitor whose layout the stream shows: `primary` if the profile
/// places a widget there, else the monitor with the most widgets.
fn source_monitor<'a>(
    profile: &'a Profile,
    primary: Option<&MonitorKey>,
) -> Option<&'a MonitorKey> {
    if let Some(primary) = primary
        && let Some(widget) = profile.widgets.iter().find(|w| &w.monitor == primary)
    {
        return Some(&widget.monitor);
    }
    let mut best: Option<(&MonitorKey, usize)> = None;
    for widget in &profile.widgets {
        let count = profile
            .widgets
            .iter()
            .filter(|w| w.monitor == widget.monitor)
            .count();
        if best.is_none_or(|(_, n)| count > n) {
            best = Some((&widget.monitor, count));
        }
    }
    best.map(|(key, _)| key)
}

/// The stream layout of `profile` (STR-01). Safe mode turns every widget off,
/// as it does on screen (PLAT-33).
pub fn layout(profile: &Profile, primary: Option<&MonitorKey>, safe_mode: bool) -> StreamLayout {
    let (canvas_w, canvas_h) = StreamCanvas::SIZE;
    let Some(source) = source_monitor(profile, primary) else {
        return StreamLayout {
            instances: Vec::new(),
            screen: StreamCanvas::SIZE,
            zoom: 1.0,
        };
    };
    let screen = (
        f64::from(source.width.max(1)),
        f64::from(source.height.max(1)),
    );
    let zoom = (canvas_w / screen.0).min(canvas_h / screen.1);
    let instances = profile
        .widgets
        .iter()
        .filter(|w| &w.monitor == source)
        .cloned()
        .map(|mut w| {
            if safe_mode {
                w.enabled = false;
            }
            w
        })
        .collect();
    StreamLayout {
        instances,
        screen,
        zoom: zoom as f32,
    }
}

/// The window's background appearance for a background setting.
pub fn appearance(background: StreamBackground) -> WindowBackgroundAppearance {
    match background {
        StreamBackground::ChromaKey => WindowBackgroundAppearance::Opaque,
        StreamBackground::Transparent => WindowBackgroundAppearance::Transparent,
    }
}

fn viewport(window: &Window) -> (f32, f32) {
    let size = window.viewport_size();
    (f32::from(size.width), f32::from(size.height))
}

pub struct StreamView {
    layer: Entity<HudLayer>,
    background: StreamBackground,
    chroma: HexColour,
    /// Scale from the source monitor to a 1920×1080 canvas.
    zoom: f32,
    _bounds: Subscription,
}

/// How much a 1920×1080 canvas must shrink to fit a window of this size.
/// Windows keeps a titled window inside the monitor, so on a 1080p screen
/// the client area is a little shorter than 1080; the layout then scales
/// down instead of being cut off.
pub fn fit(viewport: (f32, f32)) -> f32 {
    let (w, h) = StreamCanvas::SIZE;
    let scale = (f64::from(viewport.0) / w).min(f64::from(viewport.1) / h);
    if scale.is_finite() && scale > 0.0 {
        scale as f32
    } else {
        1.0
    }
}

impl StreamView {
    pub fn new(
        layout: StreamLayout,
        env: PresentEnv,
        settings: &StreamCanvas,
        hide_in_garage: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let zoom = layout.zoom;
        let scale = fit(viewport(window));
        let layer = cx.new(|cx| {
            let mut layer = HudLayer::new(layout.instances, env, layout.screen, cx);
            layer.set_zoom(zoom * scale, cx);
            layer.set_hide_in_garage(hide_in_garage, cx);
            layer
        });
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            let zoom = this.zoom * fit(viewport(window));
            this.layer.update(cx, |layer, cx| layer.set_zoom(zoom, cx));
        });
        Self {
            layer,
            background: settings.background,
            chroma: settings.chroma,
            zoom,
            _bounds: bounds,
        }
    }

    pub fn layer(&self) -> &Entity<HudLayer> {
        &self.layer
    }

    /// Applies a new layout and look (PLAT-22: changes apply live).
    pub fn update(
        &mut self,
        layout: StreamLayout,
        env: PresentEnv,
        settings: &StreamCanvas,
        hide_in_garage: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if settings.background != self.background {
            window.set_background_appearance(appearance(settings.background));
        }
        self.background = settings.background;
        self.chroma = settings.chroma;
        self.zoom = layout.zoom;
        let zoom = layout.zoom * fit(viewport(window));
        self.layer.update(cx, |layer, cx| {
            layer.set_screen(layout.screen, cx);
            layer.set_zoom(zoom, cx);
            layer.set_hide_in_garage(hide_in_garage, cx);
            layer.set_env(env, cx);
            layer.set_instances(layout.instances, cx);
        });
        cx.notify();
    }
}

impl Render for StreamView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .overflow_hidden()
            .when(self.background == StreamBackground::ChromaKey, |el| {
                el.bg(rgb(self.chroma.to_u32()))
            })
            .child(self.layer.clone())
    }
}

#[cfg(test)]
mod tests {
    use slipstream_config::{LogicalRect, WidgetKind};

    use super::*;

    fn widget(id: &str, monitor: &MonitorKey) -> WidgetInstance {
        WidgetInstance::new(
            id,
            WidgetKind::LapTimer,
            monitor.clone(),
            LogicalRect::new(10.0, 10.0, 100.0, 50.0),
        )
    }

    fn profile(widgets: Vec<WidgetInstance>) -> Profile {
        let mut profile = Profile::minimal(&MonitorKey::new("unused", 1920, 1080));
        profile.widgets = widgets;
        profile
    }

    #[test]
    fn uses_the_primary_monitor_when_it_has_widgets() {
        let primary = MonitorKey::new("a", 2560, 1440);
        let side = MonitorKey::new("b", 1920, 1080);
        let p = profile(vec![
            widget("x", &side),
            widget("y", &side),
            widget("z", &primary),
        ]);
        let out = layout(&p, Some(&primary), false);
        assert_eq!(out.instances.len(), 1);
        assert_eq!(out.screen, (2560.0, 1440.0));
        assert!((out.zoom - 0.75).abs() < 1e-6);
    }

    #[test]
    fn falls_back_to_the_busiest_monitor() {
        let primary = MonitorKey::new("a", 2560, 1440);
        let side = MonitorKey::new("b", 1920, 1080);
        let other = MonitorKey::new("c", 1280, 720);
        let p = profile(vec![
            widget("x", &other),
            widget("y", &side),
            widget("z", &side),
        ]);
        let out = layout(&p, Some(&primary), false);
        assert_eq!(out.instances.len(), 2);
        assert!((out.zoom - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ultrawide_fits_by_width() {
        let wide = MonitorKey::new("w", 3440, 1440);
        let out = layout(&profile(vec![widget("x", &wide)]), None, false);
        assert!((out.zoom - (1920.0 / 3440.0) as f32).abs() < 1e-6);
    }

    #[test]
    fn fit_scales_down_to_the_window_and_never_breaks() {
        assert!((fit((1920.0, 1080.0)) - 1.0).abs() < 1e-6);
        assert!((fit((1920.0, 1040.0)) - 1040.0 / 1080.0).abs() < 1e-6);
        assert!((fit((3840.0, 2160.0)) - 2.0).abs() < 1e-6);
        assert!((fit((0.0, 0.0)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn safe_mode_turns_widgets_off_and_empty_profiles_are_empty() {
        let key = MonitorKey::new("a", 1920, 1080);
        let out = layout(&profile(vec![widget("x", &key)]), None, true);
        assert!(out.instances.iter().all(|w| !w.enabled));
        let empty = layout(&profile(Vec::new()), None, false);
        assert!(empty.instances.is_empty());
        assert_eq!(empty.screen, StreamCanvas::SIZE);
    }
}
