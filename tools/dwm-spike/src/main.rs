//! M0 spike 3 (PRD "Milestones", risk R4): what one full-screen transparent
//! canvas costs DWM compared with one small window per widget, measured
//! against NFR-04 (GPU time per frame, all overlay windows, <= 0.5 ms at
//! 1440p).
//!
//! ```text
//! cargo run -p dwm-spike --release -- canvas  [--stress] [--preset N]
//! cargo run -p dwm-spike --release -- windows [--stress] [--preset N]
//! ```
//!
//! Both modes show the same preset layout, driven by the mock sim, with the
//! locked overlay styles (topmost, layered, click-through, no-activate). With
//! `--stress` every window also redraws on every vsync, the worst case.
//! `tools/dwm-spike/measure.ps1` samples the GPU engine counters while it
//! runs. The results are in `docs/m0-spikes.md`.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::{Theme as KitTheme, ThemeMode};
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div,
    point, px, size,
};
use slipstream_config::{
    LogicalRect, MonitorKey, Profile, Theme, Units, VisibilityMode, WidgetInstance,
};
use slipstream_telemetry::service::{ServiceOptions, TelemetryService};
use slipstream_telemetry::source::SourceRequest;
use slipstream_widgets::widgets::ddu::DduLibrary;
use slipstream_widgets::{HudLayer, HudPalette, PresentEnv, model_units};
use slipstream_win::{InputMode, NativeWindow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// One transparent window covering the monitor.
    Canvas,
    /// One window per widget, sized to the widget.
    Windows,
}

#[derive(Debug, Clone, Copy)]
struct Args {
    mode: Mode,
    stress: bool,
    preset: usize,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        mode: Mode::Canvas,
        stress: false,
        preset: 0,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "canvas" => parsed.mode = Mode::Canvas,
            "windows" => parsed.mode = Mode::Windows,
            "--stress" => parsed.stress = true,
            "--preset" => {
                let value = args.next().ok_or("--preset needs a number")?;
                parsed.preset = value.parse().map_err(|_| format!("bad preset {value}"))?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(parsed)
}

/// Window root: the layer, plus a redraw request every frame under stress.
struct Host {
    layer: Entity<HudLayer>,
    stress: bool,
    /// Frames drawn since `since`, logged every five seconds so the
    /// measured GPU time can be divided by the real frame rate.
    frames: u32,
    since: Instant,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if self.stress {
            window.request_animation_frame();
        }
        self.frames += 1;
        let elapsed = self.since.elapsed().as_secs_f64();
        if elapsed >= 5.0 {
            tracing::info!(fps = f64::from(self.frames) / elapsed, "frame rate");
            self.frames = 0;
            self.since = Instant::now();
        }
        div().size_full().child(self.layer.clone())
    }
}

fn env_for(ddus: &[toml::Table]) -> PresentEnv {
    let (library, _) = DduLibrary::from_tables(ddus);
    PresentEnv::new(model_units(&Units::default())).with_ddus(Arc::new(library))
}

/// One window to open: its screen bounds, its widgets (in window
/// coordinates) and its logical size.
struct Plan {
    bounds: Bounds<gpui_kit::Pixels>,
    instances: Vec<WidgetInstance>,
    screen: (f64, f64),
}

fn plans(mode: Mode, widgets: &[WidgetInstance], display: Bounds<gpui_kit::Pixels>) -> Vec<Plan> {
    let (w, h) = (
        f64::from(display.size.width),
        f64::from(display.size.height),
    );
    match mode {
        Mode::Canvas => vec![Plan {
            bounds: display,
            instances: widgets.to_vec(),
            screen: (w, h),
        }],
        Mode::Windows => widgets
            .iter()
            .map(|instance| {
                let r = instance.rect;
                let mut local = instance.clone();
                local.rect = LogicalRect::new(0.0, 0.0, r.width, r.height);
                Plan {
                    bounds: Bounds::new(
                        point(
                            display.origin.x + px(r.x as f32),
                            display.origin.y + px(r.y as f32),
                        ),
                        size(px(r.width as f32), px(r.height as f32)),
                    ),
                    instances: vec![local],
                    screen: (r.width, r.height),
                }
            })
            .collect(),
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}\nusage: dwm-spike canvas|windows [--stress] [--preset N]");
            std::process::exit(2);
        }
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            slipstream_widgets::hud::init(cx);
            KitTheme::change(ThemeMode::Dark, None, cx);
            cx.set_global(HudPalette::from_theme(&Theme::default()));

            let Some(display) = cx.primary_display() else {
                tracing::error!("no display");
                cx.quit();
                return;
            };
            let bounds = display.bounds();
            let monitor = MonitorKey::new(
                "spike",
                f32::from(bounds.size.width) as u32,
                f32::from(bounds.size.height) as u32,
            );
            let presets = Profile::presets(&monitor);
            let Some(profile) = presets.get(args.preset) else {
                tracing::error!(preset = args.preset, "no such preset");
                cx.quit();
                return;
            };
            let mut widgets: Vec<WidgetInstance> = profile
                .widgets
                .iter()
                .filter(|w| w.enabled)
                .cloned()
                .collect();
            for widget in &mut widgets {
                widget.visibility.mode = VisibilityMode::Always;
            }
            let plans = plans(args.mode, &widgets, bounds);
            tracing::info!(
                mode = ?args.mode,
                stress = args.stress,
                preset = %profile.name,
                windows = plans.len(),
                "opening"
            );

            let layers: Rc<RefCell<Vec<WeakEntity<HudLayer>>>> = Rc::default();
            for plan in plans {
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(plan.bounds)),
                    titlebar: None,
                    focus: false,
                    show: true,
                    kind: WindowKind::PopUp,
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    display_id: Some(display.id()),
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..WindowOptions::default()
                };
                let env = env_for(&profile.ddus);
                let stress = args.stress;
                let mode = args.mode;
                let layers = Rc::clone(&layers);
                let task = gpui_kit::open_window(options, cx, move |_, cx| {
                    let layer = cx.new(|cx| HudLayer::new(plan.instances, env, plan.screen, cx));
                    cx.new(|_| Host {
                        layer,
                        stress,
                        frames: 0,
                        since: Instant::now(),
                    })
                });
                cx.spawn(async move |cx| {
                    let Ok((window, host)) = task.await else {
                        tracing::error!("a window did not open");
                        return;
                    };
                    let native = cx
                        .update_window(window, |_, window, _| NativeWindow::from_handle(window))
                        .ok()
                        .and_then(Result::ok);
                    cx.update(|cx| {
                        layers.borrow_mut().push(host.read(cx).layer.downgrade());
                    });
                    if let Some(native) = native {
                        if mode == Mode::Canvas
                            && let Err(error) = slipstream_win::fit_to_monitor(native)
                        {
                            tracing::warn!(%error, "fit_to_monitor failed");
                        }
                        if let Err(error) =
                            slipstream_win::apply_overlay_style(native, InputMode::Locked)
                        {
                            tracing::warn!(%error, "apply_overlay_style failed");
                        }
                    }
                })
                .detach();
            }

            match TelemetryService::spawn(ServiceOptions {
                source: SourceRequest::Mock,
                ..ServiceOptions::default()
            }) {
                Ok(service) => {
                    let mut snapshots = service.snapshots();
                    cx.spawn(async move |cx| {
                        let _service = service;
                        while snapshots.changed().await.is_ok() {
                            let snapshot = Arc::clone(&snapshots.borrow_and_update());
                            let now = Instant::now();
                            let targets: Vec<_> = layers.borrow().clone();
                            for layer in targets {
                                let _ = layer.update(cx, |layer, cx| {
                                    layer.push_snapshot(Arc::clone(&snapshot), now, cx);
                                });
                            }
                        }
                    })
                    .detach();
                }
                Err(error) => tracing::error!(%error, "mock sim did not start"),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modes_and_flags() {
        let args = |list: &[&str]| parse_args(list.iter().map(|s| (*s).to_string()));
        assert!(matches!(
            args(&["windows", "--stress"]),
            Ok(Args {
                mode: Mode::Windows,
                stress: true,
                preset: 0
            })
        ));
        assert!(matches!(
            args(&["--preset", "2"]),
            Ok(Args {
                mode: Mode::Canvas,
                stress: false,
                preset: 2
            })
        ));
        assert!(args(&["--preset"]).is_err());
        assert!(args(&["bogus"]).is_err());
    }
}
