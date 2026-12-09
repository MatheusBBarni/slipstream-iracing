//! The widget contract and its host entity.
//!
//! A widget is a pure view of `(snapshot, settings)` (CLAUDE.md). It splits
//! into two functions:
//!
//! * [`Widget::present`] turns a snapshot into a small presentation value:
//!   formatted text, colours by role, fractions. It is pure and testable
//!   without GPUI, and it holds no racing logic: gaps, fuel and standings are
//!   already in the snapshot.
//! * [`Widget::render`] turns that presentation into elements.
//!
//! [`WidgetView`] hosts one widget instance as a GPUI entity. It derives the
//! presentation at the widget's rate ([`UpdateGate`]) and calls `cx.notify()`
//! only when the presentation changed, so each widget re-renders on its own
//! schedule. A panic while presenting, rendering or painting is caught at this
//! boundary, logged, and shown as an error state (NFR-11).

use std::any::Any;
use std::cell::Cell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, Styled, Window, div, px,
};
use slipstream_config::{WidgetInstance, WidgetKind};
use slipstream_model::RaceSnapshot;
use slipstream_model::format::{FuelUnit, SpeedUnit, TempUnit, Units};

use crate::palette::HudPalette;
use crate::parts;
use crate::rate::UpdateGate;
use crate::scope::rem_scope;
use crate::settings::{SettingField, SettingsIssues, WidgetSettings, read_settings};

/// The rem of a widget at 100% scale and font scale. Widget content is sized
/// in rems from it, so scale and font scale resize text, gaps and bars
/// together.
pub const BASE_REM: f32 = 14.0;

/// Inputs to presentation that are not part of the snapshot.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PresentEnv {
    /// Display units for this widget (PLAT-25).
    pub units: Units,
    /// Friends' customer ids. Compared locally only, never logged (NFR-24).
    pub friends: Arc<HashSet<i32>>,
    /// The profile's DDU definitions, compiled (W7).
    pub ddus: Arc<crate::widgets::ddu::DduLibrary>,
}

impl PresentEnv {
    /// An environment with these units and no friends.
    #[must_use]
    pub fn new(units: Units) -> Self {
        Self {
            units,
            friends: Arc::default(),
            ddus: Arc::default(),
        }
    }

    /// Sets the friend list from the config's string ids.
    #[must_use]
    pub fn with_friends<'a>(mut self, ids: impl IntoIterator<Item = &'a str>) -> Self {
        self.friends = Arc::new(
            ids.into_iter()
                .filter_map(|id| id.trim().parse().ok())
                .collect(),
        );
        self
    }

    /// Sets the compiled DDU definitions of the active profile.
    #[must_use]
    pub fn with_ddus(mut self, ddus: Arc<crate::widgets::ddu::DduLibrary>) -> Self {
        self.ddus = ddus;
        self
    }
}

/// The environment a widget presents with: the global one, with the
/// instance's unit override applied (PLAT-25).
fn effective_env(env: &PresentEnv, instance: &WidgetInstance) -> PresentEnv {
    match &instance.units_override {
        Some(units) => PresentEnv {
            units: model_units(units),
            ..env.clone()
        },
        None => env.clone(),
    }
}

/// Converts the config's units to the model's.
#[must_use]
pub fn model_units(units: &slipstream_config::Units) -> Units {
    Units {
        speed: match units.speed {
            slipstream_config::SpeedUnit::Mph => SpeedUnit::Mph,
            _ => SpeedUnit::Kph,
        },
        fuel: match units.fuel {
            slipstream_config::FuelUnit::Gallons => FuelUnit::Gallons,
            _ => FuelUnit::Litres,
        },
        temp: match units.temperature {
            slipstream_config::TemperatureUnit::Fahrenheit => TempUnit::Fahrenheit,
            _ => TempUnit::Celsius,
        },
    }
}

/// One widget type (W1-W15).
pub trait Widget: 'static {
    /// Typed settings with a schema for the inspector.
    type Settings: WidgetSettings;
    /// What the widget shows this frame.
    type View: PartialEq + 'static;

    /// The widget's kind in profiles.
    const KIND: WidgetKind;
    /// Default update rate in Hz (PRD "Update rates per consumer").
    const DEFAULT_HZ: u32;

    /// Derives the presentation. Pure: no I/O, no retained state.
    fn present(snapshot: &RaceSnapshot, settings: &Self::Settings, env: &PresentEnv) -> Self::View;

    /// Renders a presentation with the widget's palette.
    fn render(
        view: &Self::View,
        settings: &Self::Settings,
        palette: &HudPalette,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

/// Type-erased widget slot, so one host can hold any widget.
trait AnySlot {
    fn present(&mut self, snapshot: &RaceSnapshot, env: &PresentEnv) -> Result<bool, String>;
    fn render(
        &self,
        palette: &HudPalette,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<AnyElement, String>;
    fn set_settings(&mut self, table: &toml::Table) -> SettingsIssues;
    fn default_hz(&self) -> u32;
    fn schema(&self) -> &'static [SettingField];
    fn settings_any(&self) -> &dyn Any;
    fn settings_table(&self) -> toml::Table;
}

struct Slot<W: Widget> {
    settings: W::Settings,
    view: Option<W::View>,
}

impl<W: Widget> AnySlot for Slot<W> {
    fn present(&mut self, snapshot: &RaceSnapshot, env: &PresentEnv) -> Result<bool, String> {
        let settings = &self.settings;
        let view = catch_widget_panic(|| W::present(snapshot, settings, env))?;
        if self.view.as_ref() == Some(&view) {
            Ok(false)
        } else {
            self.view = Some(view);
            Ok(true)
        }
    }

    fn render(
        &self,
        palette: &HudPalette,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<AnyElement, String> {
        match &self.view {
            Some(view) => {
                catch_widget_panic(|| W::render(view, &self.settings, palette, window, cx))
            }
            None => Ok(parts::panel(palette).into_any_element()),
        }
    }

    fn set_settings(&mut self, table: &toml::Table) -> SettingsIssues {
        let (settings, issues) = read_settings::<W::Settings>(table);
        if settings != self.settings {
            self.settings = settings;
            self.view = None;
        }
        issues
    }

    fn default_hz(&self) -> u32 {
        W::DEFAULT_HZ
    }

    fn schema(&self) -> &'static [SettingField] {
        W::Settings::schema()
    }

    fn settings_any(&self) -> &dyn Any {
        &self.settings
    }

    fn settings_table(&self) -> toml::Table {
        crate::settings::write_settings(&self.settings)
    }
}

thread_local! {
    /// How many widget boundaries are catching panics on this thread.
    static CATCHING: Cell<u32> = const { Cell::new(0) };
}

/// True while a widget boundary on this thread will catch a panic (NFR-11).
/// The crash hook uses it to log such a panic instead of writing a crash
/// report for it, since the app keeps running.
#[must_use]
pub fn panic_is_caught() -> bool {
    CATCHING.with(|c| c.get() > 0)
}

/// Runs widget code, catching a panic as its message.
pub(crate) fn catch_widget_panic<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    CATCHING.with(|c| c.set(c.get() + 1));
    let result = catch_unwind(AssertUnwindSafe(f));
    CATCHING.with(|c| c.set(c.get().saturating_sub(1)));
    result.map_err(|payload| panic_message(payload.as_ref()))
}

/// Widgets that show safety signals (radar, flags, pit limiter). They are
/// never slowed below the sim rate, whatever their rate setting says.
fn is_safety(kind: WidgetKind) -> bool {
    matches!(
        kind,
        WidgetKind::RadarBars | WidgetKind::Flags | WidgetKind::PitHelper
    )
}

/// The rate an instance runs at: its setting or the kind's default, with
/// safety widgets held at the real-time rate or faster.
fn effective_hz(instance: &WidgetInstance, default_hz: u32) -> u32 {
    let hz = instance.update_hz.unwrap_or(default_hz);
    if is_safety(instance.kind) {
        hz.max(crate::rate::hz::REALTIME)
    } else {
        hz
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_owned())
}

fn slot_for(kind: WidgetKind) -> Box<dyn AnySlot> {
    use crate::widgets::*;
    fn make<W: Widget>() -> Box<dyn AnySlot> {
        Box::new(Slot::<W> {
            settings: W::Settings::default(),
            view: None,
        })
    }
    match kind {
        WidgetKind::LapTimer => make::<lap_timer::LapTimer>(),
        WidgetKind::SessionHeader => make::<session_header::SessionHeader>(),
        WidgetKind::Standings => make::<standings::StandingsWidget>(),
        WidgetKind::Relative => make::<relative::RelativeWidget>(),
        WidgetKind::InputTrace => make::<input_trace::InputTrace>(),
        WidgetKind::Tachometer => make::<tachometer::Tachometer>(),
        WidgetKind::Ddu => make::<ddu::Ddu>(),
        WidgetKind::FuelCalculator => make::<fuel::FuelCalculator>(),
        WidgetKind::RadarBars => make::<radar::RadarBars>(),
        WidgetKind::TrackMap => make::<track_map::TrackMap>(),
        WidgetKind::Flags => make::<flags::Flags>(),
        WidgetKind::PitHelper => make::<pit_helper::PitHelper>(),
        WidgetKind::Weather => make::<weather::Weather>(),
        WidgetKind::GarageCover => make::<garage_cover::GarageCover>(),
        WidgetKind::TelemetryInspector => make::<inspector::TelemetryInspector>(),
    }
}

/// One widget kind presented without a window or entity, for headless runs
/// such as the soak test (NFR-10). It keeps the last view, like the live
/// host, and catches a panic in `present` the same way (NFR-11).
pub struct HeadlessWidget {
    kind: WidgetKind,
    slot: Box<dyn AnySlot>,
}

impl HeadlessWidget {
    /// A widget of this kind with default settings.
    #[must_use]
    pub fn new(kind: WidgetKind) -> Self {
        Self {
            kind,
            slot: slot_for(kind),
        }
    }

    /// The widget's kind.
    #[must_use]
    pub fn kind(&self) -> WidgetKind {
        self.kind
    }

    /// Replaces the settings from a profile table.
    pub fn set_settings(&mut self, table: &toml::Table) -> SettingsIssues {
        self.slot.set_settings(table)
    }

    /// Presents one snapshot. `Ok(true)` when the view changed; `Err` holds
    /// the message of a caught panic.
    pub fn present(&mut self, snapshot: &RaceSnapshot, env: &PresentEnv) -> Result<bool, String> {
        self.slot.present(snapshot, env)
    }
}

impl std::fmt::Debug for HeadlessWidget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeadlessWidget")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// The settings schema of a widget kind, for the inspector (EDIT-04).
#[must_use]
pub fn schema_for(kind: WidgetKind) -> &'static [SettingField] {
    slot_for(kind).schema()
}

/// A widget's complete settings: `table` read onto the defaults, clamped,
/// and written back with every key. Unreadable keys fall back to defaults.
/// The inspector edits this table and stores it on the instance.
#[must_use]
pub fn normalised_settings(kind: WidgetKind, table: &toml::Table) -> toml::Table {
    let mut slot = slot_for(kind);
    slot.set_settings(table);
    slot.settings_table()
}

/// The default update rate of a widget kind.
#[must_use]
pub fn default_hz(kind: WidgetKind) -> u32 {
    slot_for(kind).default_hz()
}

/// Hosts one placed widget: its settings, presentation and update rate.
///
/// The owner (the monitor canvas) places it at the instance's rectangle and
/// pushes every snapshot with [`WidgetView::push_snapshot`].
pub struct WidgetView {
    instance: WidgetInstance,
    slot: Box<dyn AnySlot>,
    gate: UpdateGate,
    /// The environment as given (global units).
    base_env: PresentEnv,
    /// `base_env` with the instance's unit override applied (PLAT-25).
    env: PresentEnv,
    failure: Option<String>,
    settings_issues: SettingsIssues,
    zoom: f32,
}

impl WidgetView {
    /// Creates the host for `instance`.
    #[must_use]
    pub fn new(instance: WidgetInstance, env: PresentEnv) -> Self {
        let mut slot = slot_for(instance.kind);
        let settings_issues = slot.set_settings(&instance.settings);
        let hz = effective_hz(&instance, slot.default_hz());
        let effective = effective_env(&env, &instance);
        Self {
            instance,
            slot,
            gate: UpdateGate::new(hz),
            env: effective,
            base_env: env,
            failure: None,
            settings_issues,
            zoom: 1.0,
        }
    }

    /// The placed instance.
    #[must_use]
    pub fn instance(&self) -> &WidgetInstance {
        &self.instance
    }

    /// Keys of the instance's settings that could not be read.
    #[must_use]
    pub fn settings_issues(&self) -> &SettingsIssues {
        &self.settings_issues
    }

    /// The widget's typed settings, for the inspector.
    #[must_use]
    pub fn settings_any(&self) -> &dyn Any {
        self.slot.settings_any()
    }

    /// True after the widget failed; it then shows its error state.
    #[must_use]
    pub fn has_failed(&self) -> bool {
        self.failure.is_some()
    }

    /// Replaces the instance (settings, rate, scale, opacity) and re-presents
    /// on the next snapshot.
    pub fn set_instance(&mut self, instance: WidgetInstance, cx: &mut Context<Self>) {
        if instance.kind != self.instance.kind {
            self.slot = slot_for(instance.kind);
        }
        self.settings_issues = self.slot.set_settings(&instance.settings);
        self.gate
            .set_hz(effective_hz(&instance, self.slot.default_hz()));
        self.gate.invalidate();
        self.failure = None;
        self.instance = instance;
        self.env = effective_env(&self.base_env, &self.instance);
        cx.notify();
    }

    /// Scales the rendered content, for previews (the gallery, the editor
    /// thumbnail). The overlay renders at 1.0.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = if zoom.is_finite() {
            zoom.clamp(0.1, 4.0)
        } else {
            1.0
        };
        if (zoom - self.zoom).abs() > f32::EPSILON {
            self.zoom = zoom;
            cx.notify();
        }
    }

    /// Replaces the environment (units, friends).
    pub fn set_env(&mut self, env: PresentEnv) {
        self.env = effective_env(&env, &self.instance);
        self.base_env = env;
        self.gate.invalidate();
    }

    /// Offers a snapshot. Presents it if the widget is due, and notifies only
    /// when the presentation changed.
    pub fn push_snapshot(&mut self, snapshot: &RaceSnapshot, now: Instant, cx: &mut Context<Self>) {
        if self.failure.is_some() || !self.gate.should_update(now, snapshot) {
            return;
        }
        match self.slot.present(snapshot, &self.env) {
            Ok(true) => cx.notify(),
            Ok(false) => {}
            Err(message) => {
                tracing::error!(
                    widget = self.instance.kind.key(),
                    id = %self.instance.id,
                    %message,
                    "widget failed while presenting"
                );
                self.failure = Some(message);
                cx.notify();
            }
        }
    }

    /// The rem for this widget's content.
    fn rem(&self, palette: &HudPalette) -> f32 {
        BASE_REM * self.instance.scale as f32 * palette.font_scale * self.zoom
    }
}

impl Render for WidgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx
            .try_global::<HudPalette>()
            .copied()
            .unwrap_or_default()
            .with_opacity(self.instance.opacity);
        let rendered = if self.failure.is_some() {
            None
        } else {
            match self.slot.render(&palette, window, cx) {
                Ok(element) => Some(element),
                Err(message) => {
                    tracing::error!(
                        widget = self.instance.kind.key(),
                        id = %self.instance.id,
                        %message,
                        "widget failed while rendering"
                    );
                    self.failure = Some(message);
                    None
                }
            }
        };
        let body = rendered.unwrap_or_else(|| {
            parts::failed(self.instance.kind.display_name(), &palette).into_any_element()
        });
        div()
            .size_full()
            .child(rem_scope(px(self.rem(&palette)), body))
    }
}

/// Presents and renders one widget kind without an entity, for the gallery
/// and tests.
pub fn present_and_render<W: Widget>(
    snapshot: &RaceSnapshot,
    settings: &W::Settings,
    env: &PresentEnv,
    palette: &HudPalette,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let view = W::present(snapshot, settings, env);
    W::render(&view, settings, palette, window, cx)
}
