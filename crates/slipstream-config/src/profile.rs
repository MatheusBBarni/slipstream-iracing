//! Profiles, widget instances and the shipped layout presets (PLAT-20, EDIT-09).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::app::{SessionKind, Theme, Units};

/// Name of the Broadcast preset profile.
pub const BROADCAST: &str = "Broadcast";
/// Name of the Minimal preset profile.
pub const MINIMAL: &str = "Minimal";
/// Name of the Endurance preset profile.
pub const ENDURANCE: &str = "Endurance";

/// Longest accepted profile name, in characters.
pub const MAX_PROFILE_NAME_LEN: usize = 64;

/// Highest per-widget update rate override.
pub const MAX_WIDGET_HZ: u32 = 60;

/// Widget scale range.
pub const SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.25..=4.0;

/// The preset layouts are designed on a 2560×1440 logical canvas and scaled to the target.
const DESIGN_WIDTH: f64 = 2560.0;
const DESIGN_HEIGHT: f64 = 1440.0;
const MARGIN: f64 = 24.0;

/// Widget types (PRD widget catalog W1-W15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    /// W1.
    LapTimer,
    /// W2.
    SessionHeader,
    /// W3.
    Standings,
    /// W4.
    Relative,
    /// W5.
    InputTrace,
    /// W6.
    Tachometer,
    /// W7.
    Ddu,
    /// W8.
    FuelCalculator,
    /// W9.
    RadarBars,
    /// W10.
    TrackMap,
    /// W11.
    Flags,
    /// W12.
    PitHelper,
    /// W13.
    Weather,
    /// W14.
    GarageCover,
    /// W15.
    TelemetryInspector,
}

impl WidgetKind {
    /// Every kind, in catalog order.
    pub const ALL: [Self; 15] = [
        Self::LapTimer,
        Self::SessionHeader,
        Self::Standings,
        Self::Relative,
        Self::InputTrace,
        Self::Tachometer,
        Self::Ddu,
        Self::FuelCalculator,
        Self::RadarBars,
        Self::TrackMap,
        Self::Flags,
        Self::PitHelper,
        Self::Weather,
        Self::GarageCover,
        Self::TelemetryInspector,
    ];

    /// The snake_case key used in TOML and in widget ids (`lap_timer`).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::LapTimer => "lap_timer",
            Self::SessionHeader => "session_header",
            Self::Standings => "standings",
            Self::Relative => "relative",
            Self::InputTrace => "input_trace",
            Self::Tachometer => "tachometer",
            Self::Ddu => "ddu",
            Self::FuelCalculator => "fuel_calculator",
            Self::RadarBars => "radar_bars",
            Self::TrackMap => "track_map",
            Self::Flags => "flags",
            Self::PitHelper => "pit_helper",
            Self::Weather => "weather",
            Self::GarageCover => "garage_cover",
            Self::TelemetryInspector => "telemetry_inspector",
        }
    }

    /// Human-readable name for the widget library.
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::LapTimer => "Lap Timer",
            Self::SessionHeader => "Session Header",
            Self::Standings => "Standings",
            Self::Relative => "Relative",
            Self::InputTrace => "Input Trace",
            Self::Tachometer => "Tachometer",
            Self::Ddu => "DDU",
            Self::FuelCalculator => "Fuel Calculator",
            Self::RadarBars => "Radar Bars",
            Self::TrackMap => "Track Map",
            Self::Flags => "Flags",
            Self::PitHelper => "Pitlane Helper",
            Self::Weather => "Weather",
            Self::GarageCover => "Garage Cover",
            Self::TelemetryInspector => "Telemetry Inspector",
        }
    }

    /// Default size `(width, height)` in logical pixels at 100% scale.
    #[must_use]
    pub fn default_size(self) -> (f64, f64) {
        match self {
            Self::LapTimer => (320.0, 140.0),
            Self::SessionHeader => (760.0, 36.0),
            Self::Standings => (560.0, 420.0),
            Self::Relative => (440.0, 300.0),
            Self::InputTrace => (400.0, 120.0),
            Self::Tachometer => (480.0, 60.0),
            Self::Ddu => (640.0, 300.0),
            Self::FuelCalculator => (360.0, 220.0),
            Self::RadarBars => (760.0, 200.0),
            Self::TrackMap => (360.0, 360.0),
            Self::Flags => (240.0, 120.0),
            Self::PitHelper => (320.0, 120.0),
            Self::Weather => (220.0, 160.0),
            Self::GarageCover => (640.0, 360.0),
            Self::TelemetryInspector => (480.0, 600.0),
        }
    }

    /// Default visibility mode: the garage cover shows in the garage, everything else on
    /// track.
    #[must_use]
    pub fn default_visibility_mode(self) -> VisibilityMode {
        match self {
            Self::GarageCover => VisibilityMode::InGarage,
            _ => VisibilityMode::OnTrack,
        }
    }
}

/// Identifies a monitor (PLAT-13): device id plus size. `width` and `height` are the
/// monitor's size in logical pixels, the same space as [`LogicalRect`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MonitorKey {
    /// OS device id (e.g. `\\.\DISPLAY1`).
    pub device_id: String,
    /// Logical width.
    pub width: u32,
    /// Logical height.
    pub height: u32,
}

impl MonitorKey {
    /// Creates a key.
    #[must_use]
    pub fn new(device_id: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            device_id: device_id.into(),
            width,
            height,
        }
    }

    fn size(&self) -> (f64, f64) {
        (f64::from(self.width), f64::from(self.height))
    }
}

/// A rectangle in logical pixels, relative to its monitor's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct LogicalRect {
    /// Left.
    pub x: f64,
    /// Top.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl LogicalRect {
    /// Creates a rectangle.
    #[must_use]
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// A copy moved (and shrunk if needed) to lie inside a `width`×`height` area.
    #[must_use]
    pub fn clamped_inside(self, width: f64, height: f64) -> Self {
        let w = finite_or(self.width, 1.0).clamp(1.0, width.max(1.0));
        let h = finite_or(self.height, 1.0).clamp(1.0, height.max(1.0));
        Self {
            x: finite_or(self.x, 0.0).clamp(0.0, (width - w).max(0.0)),
            y: finite_or(self.y, 0.0).clamp(0.0, (height - h).max(0.0)),
            width: w,
            height: h,
        }
    }

    /// Moves the rectangle from monitor `from` to `to`, keeping its position relative to the
    /// monitor size and its logical size, then clamps it inside `to`.
    #[must_use]
    pub fn relocated(self, from: &MonitorKey, to: &MonitorKey) -> Self {
        let (from_w, from_h) = from.size();
        let (to_w, to_h) = to.size();
        let rel = |value: f64, size: f64| if size > 0.0 { value / size } else { 0.0 };
        Self {
            x: (rel(self.x, from_w) * to_w).round(),
            y: (rel(self.y, from_h) * to_h).round(),
            ..self
        }
        .clamped_inside(to_w, to_h)
    }
}

fn finite_or(value: f64, default: f64) -> f64 {
    if value.is_finite() { value } else { default }
}

/// When a widget is shown (PLAT-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityMode {
    /// Whenever the sim is running.
    Always,
    /// On track or spectating.
    #[default]
    OnTrack,
    /// In the garage.
    InGarage,
    /// Never.
    Never,
}

/// Visibility mode plus per-session toggles (PLAT-02, PLAT-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Visibility {
    /// Mode.
    pub mode: VisibilityMode,
    /// Show in races.
    pub race: bool,
    /// Show in lone qualifying.
    pub lone_qualify: bool,
    /// Show in open qualifying.
    pub open_qualify: bool,
    /// Show in practice.
    pub practice: bool,
    /// Show in offline testing.
    pub offline_testing: bool,
}

impl Default for Visibility {
    fn default() -> Self {
        Self::with_mode(VisibilityMode::OnTrack)
    }
}

impl Visibility {
    /// All sessions enabled with `mode`.
    #[must_use]
    pub const fn with_mode(mode: VisibilityMode) -> Self {
        Self {
            mode,
            race: true,
            lone_qualify: true,
            open_qualify: true,
            practice: true,
            offline_testing: true,
        }
    }

    /// Whether the per-session toggle allows `session`.
    #[must_use]
    pub fn allows_session(&self, session: SessionKind) -> bool {
        match session {
            SessionKind::Race => self.race,
            SessionKind::LoneQualify => self.lone_qualify,
            SessionKind::OpenQualify => self.open_qualify,
            SessionKind::Practice => self.practice,
            SessionKind::OfflineTesting => self.offline_testing,
        }
    }
}

/// One placed widget in a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WidgetInstance {
    /// Stable id `kind-N`, unique within the profile.
    pub id: String,
    /// Widget type.
    pub kind: WidgetKind,
    /// Shown at all.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Monitor the widget lives on.
    pub monitor: MonitorKey,
    /// Position and size in logical pixels.
    pub rect: LogicalRect,
    /// Content scale, clamped to [`SCALE_RANGE`].
    #[serde(default = "unit_scale")]
    pub scale: f64,
    /// Background opacity override (`0.0..=1.0`); `None` uses the theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// When the widget is shown.
    #[serde(default)]
    pub visibility: Visibility,
    /// Update rate override in Hz (`1..=60`); `None` uses the widget's default rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_hz: Option<u32>,
    /// Locked against accidental moves in edit mode (EDIT-08).
    #[serde(default)]
    pub locked: bool,
    /// Unit override for this widget (PLAT-25); `None` uses the global units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units_override: Option<Units>,
    /// Widget-specific settings; each widget owns its schema.
    #[serde(default)]
    pub settings: toml::Table,
}

fn yes() -> bool {
    true
}

fn unit_scale() -> f64 {
    1.0
}

impl WidgetInstance {
    /// An enabled widget with default settings.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        kind: WidgetKind,
        monitor: MonitorKey,
        rect: LogicalRect,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            enabled: true,
            monitor,
            rect,
            scale: 1.0,
            opacity: None,
            visibility: Visibility::with_mode(kind.default_visibility_mode()),
            update_hz: None,
            locked: false,
            units_override: None,
            settings: toml::Table::new(),
        }
    }

    /// Clamps scale, opacity, update rate and rectangle into range.
    pub fn normalise(&mut self) {
        self.scale = if self.scale.is_nan() {
            1.0
        } else {
            self.scale.clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end())
        };
        self.opacity = self
            .opacity
            .filter(|o| !o.is_nan())
            .map(|o| o.clamp(0.0, 1.0));
        self.update_hz = self.update_hz.map(|hz| hz.clamp(1, MAX_WIDGET_HZ));
        let (default_w, default_h) = self.kind.default_size();
        self.rect = LogicalRect {
            x: finite_or(self.rect.x, 0.0),
            y: finite_or(self.rect.y, 0.0),
            width: positive_or(self.rect.width, default_w),
            height: positive_or(self.rect.height, default_h),
        };
    }
}

fn positive_or(value: f64, default: f64) -> f64 {
    if value.is_finite() && value >= 1.0 {
        value
    } else {
        default
    }
}

/// A named layout: widgets, DDU definitions and an optional theme override (PLAT-20).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Profile {
    /// Unique name (case-insensitive).
    pub name: String,
    /// Theme override; `None` uses the global theme.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_override: Option<Theme>,
    /// Placed widgets.
    pub widgets: Vec<WidgetInstance>,
    /// DDU definitions, opaque here; `slipstream-ddu` owns their schema.
    pub ddus: Vec<toml::Table>,
}

impl Profile {
    /// An empty profile.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// The widget with `id`.
    #[must_use]
    pub fn widget(&self, id: &str) -> Option<&WidgetInstance> {
        self.widgets.iter().find(|w| w.id == id)
    }

    /// The widget with `id`, mutably.
    pub fn widget_mut(&mut self, id: &str) -> Option<&mut WidgetInstance> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    /// A fresh id `kind-N` with the smallest unused `N >= 1`.
    #[must_use]
    pub fn next_widget_id(&self, kind: WidgetKind) -> String {
        let used: HashSet<&str> = self.widgets.iter().map(|w| w.id.as_str()).collect();
        next_free_id(kind, &used)
    }

    /// Adds a widget of `kind` at `rect` (or its default size at the top-left when `None`)
    /// and returns its id.
    pub fn add_widget(
        &mut self,
        kind: WidgetKind,
        monitor: MonitorKey,
        rect: Option<LogicalRect>,
    ) -> String {
        let (w, h) = kind.default_size();
        let id = self.next_widget_id(kind);
        let rect = rect.unwrap_or(LogicalRect::new(MARGIN, MARGIN, w, h));
        self.widgets
            .push(WidgetInstance::new(id.clone(), kind, monitor, rect));
        id
    }

    /// Removes the widget with `id`; returns it if it existed.
    pub fn remove_widget(&mut self, id: &str) -> Option<WidgetInstance> {
        let index = self.widgets.iter().position(|w| w.id == id)?;
        Some(self.widgets.remove(index))
    }

    /// Normalises every widget and the theme override, and gives duplicate or empty widget
    /// ids fresh `kind-N` ids. Called after every load and import.
    pub fn normalise(&mut self) {
        self.name = self.name.trim().to_owned();
        self.theme_override = self.theme_override.map(Theme::normalised);
        let mut seen: HashSet<String> = HashSet::new();
        for index in 0..self.widgets.len() {
            self.widgets[index].normalise();
            let id = &self.widgets[index].id;
            if id.trim().is_empty() || seen.contains(id) {
                let used: HashSet<&str> = seen
                    .iter()
                    .map(String::as_str)
                    .chain(self.widgets.iter().map(|w| w.id.as_str()))
                    .collect();
                let fresh = next_free_id(self.widgets[index].kind, &used);
                self.widgets[index].id = fresh;
            }
            seen.insert(self.widgets[index].id.clone());
        }
    }

    /// Broadcast preset, mirroring the reference HUD (EDIT-09): lap timer top-left, session
    /// header top-centre, track map left, standings bottom-left, DDU bottom-centre, radar
    /// bars centre.
    #[must_use]
    pub fn broadcast(monitor: &MonitorKey) -> Self {
        preset(
            BROADCAST,
            monitor,
            &[
                (
                    WidgetKind::LapTimer,
                    Anchor::TopLeft {
                        x: MARGIN,
                        y: MARGIN,
                    },
                ),
                (WidgetKind::SessionHeader, Anchor::TopCentre { y: 12.0 }),
                (
                    WidgetKind::TrackMap,
                    Anchor::TopLeft {
                        x: MARGIN,
                        y: 300.0,
                    },
                ),
                (
                    WidgetKind::Standings,
                    Anchor::BottomLeft {
                        x: MARGIN,
                        bottom: MARGIN,
                    },
                ),
                (WidgetKind::Ddu, Anchor::BottomCentre { bottom: MARGIN }),
                (WidgetKind::RadarBars, Anchor::Centre),
            ],
        )
    }

    /// Minimal preset (EDIT-09): relative, DDU and radar bars.
    #[must_use]
    pub fn minimal(monitor: &MonitorKey) -> Self {
        preset(
            MINIMAL,
            monitor,
            &[
                (
                    WidgetKind::Relative,
                    Anchor::BottomLeft {
                        x: 1708.0,
                        bottom: 360.0,
                    },
                ),
                (WidgetKind::Ddu, Anchor::BottomCentre { bottom: MARGIN }),
                (WidgetKind::RadarBars, Anchor::Centre),
            ],
        )
    }

    /// Endurance preset (EDIT-09): fuel calculator, pit helper and standings, plus relative
    /// and lap timer.
    #[must_use]
    pub fn endurance(monitor: &MonitorKey) -> Self {
        preset(
            ENDURANCE,
            monitor,
            &[
                (
                    WidgetKind::LapTimer,
                    Anchor::TopLeft {
                        x: MARGIN,
                        y: MARGIN,
                    },
                ),
                (
                    WidgetKind::Standings,
                    Anchor::BottomLeft {
                        x: MARGIN,
                        bottom: MARGIN,
                    },
                ),
                (
                    WidgetKind::Relative,
                    Anchor::TopRight {
                        right: MARGIN,
                        y: 300.0,
                    },
                ),
                (
                    WidgetKind::FuelCalculator,
                    Anchor::TopRight {
                        right: MARGIN,
                        y: 640.0,
                    },
                ),
                (
                    WidgetKind::PitHelper,
                    Anchor::TopRight {
                        right: MARGIN,
                        y: 884.0,
                    },
                ),
            ],
        )
    }

    /// The three shipped presets.
    #[must_use]
    pub fn presets(monitor: &MonitorKey) -> Vec<Self> {
        vec![
            Self::broadcast(monitor),
            Self::minimal(monitor),
            Self::endurance(monitor),
        ]
    }
}

fn next_free_id(kind: WidgetKind, used: &HashSet<&str>) -> String {
    (1..)
        .map(|n: u64| format!("{}-{n}", kind.key()))
        .find(|id| !used.contains(id.as_str()))
        .unwrap_or_else(|| kind.key().to_owned())
}

/// Where a preset widget sits on the 2560×1440 design canvas.
#[derive(Debug, Clone, Copy)]
enum Anchor {
    TopLeft { x: f64, y: f64 },
    TopRight { right: f64, y: f64 },
    TopCentre { y: f64 },
    BottomLeft { x: f64, bottom: f64 },
    BottomCentre { bottom: f64 },
    Centre,
}

impl Anchor {
    fn design_rect(self, (w, h): (f64, f64)) -> LogicalRect {
        let (x, y) = match self {
            Self::TopLeft { x, y } => (x, y),
            Self::TopRight { right, y } => (DESIGN_WIDTH - right - w, y),
            Self::TopCentre { y } => ((DESIGN_WIDTH - w) / 2.0, y),
            Self::BottomLeft { x, bottom } => (x, DESIGN_HEIGHT - bottom - h),
            Self::BottomCentre { bottom } => ((DESIGN_WIDTH - w) / 2.0, DESIGN_HEIGHT - bottom - h),
            Self::Centre => ((DESIGN_WIDTH - w) / 2.0, (DESIGN_HEIGHT - h) / 2.0),
        };
        LogicalRect::new(x, y, w, h)
    }
}

/// Places preset widgets: centres scale per axis with the monitor, sizes scale uniformly
/// (so widgets keep their aspect ratio on ultrawide monitors), then each rect is rounded to
/// whole pixels and clamped inside the monitor.
fn preset(name: &str, monitor: &MonitorKey, widgets: &[(WidgetKind, Anchor)]) -> Profile {
    let (mon_w, mon_h) = monitor.size();
    let (sx, sy) = if mon_w > 0.0 && mon_h > 0.0 {
        (mon_w / DESIGN_WIDTH, mon_h / DESIGN_HEIGHT)
    } else {
        (1.0, 1.0)
    };
    let size_scale = sx.min(sy);
    let mut profile = Profile::new(name);
    for (kind, anchor) in widgets {
        let design = anchor.design_rect(kind.default_size());
        let centre_x = (design.x + design.width / 2.0) * sx;
        let centre_y = (design.y + design.height / 2.0) * sy;
        let width = (design.width * size_scale).round();
        let height = (design.height * size_scale).round();
        let rect = LogicalRect::new(
            (centre_x - width / 2.0).round(),
            (centre_y - height / 2.0).round(),
            width,
            height,
        )
        .clamped_inside(mon_w, mon_h);
        profile.add_widget(*kind, monitor.clone(), Some(rect));
    }
    profile
}

/// Moves widgets whose monitor is no longer connected (PLAT-15). A widget whose device is
/// still present at a different size is rescaled onto it; otherwise it moves to `primary`.
/// Either way it keeps its position relative to the monitor size and is clamped inside.
/// Returns the ids of the widgets that moved.
pub fn recover_layout(
    widgets: &mut [WidgetInstance],
    available_monitors: &[MonitorKey],
    primary: &MonitorKey,
) -> Vec<String> {
    let mut moved = Vec::new();
    for widget in widgets {
        if available_monitors.contains(&widget.monitor) {
            continue;
        }
        let target = available_monitors
            .iter()
            .find(|m| m.device_id == widget.monitor.device_id)
            .unwrap_or(primary)
            .clone();
        widget.rect = widget.rect.relocated(&widget.monitor, &target);
        widget.monitor = target;
        moved.push(widget.id.clone());
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qhd() -> MonitorKey {
        MonitorKey::new(r"\\.\DISPLAY1", 2560, 1440)
    }

    fn fhd(id: &str) -> MonitorKey {
        MonitorKey::new(id, 1920, 1080)
    }

    fn inside(rect: LogicalRect, monitor: &MonitorKey) -> bool {
        rect.x >= 0.0
            && rect.y >= 0.0
            && rect.x + rect.width <= f64::from(monitor.width)
            && rect.y + rect.height <= f64::from(monitor.height)
    }

    #[test]
    fn broadcast_places_reference_widgets() {
        let profile = Profile::broadcast(&qhd());
        let kinds: Vec<_> = profile.widgets.iter().map(|w| w.kind).collect();
        assert_eq!(
            kinds,
            [
                WidgetKind::LapTimer,
                WidgetKind::SessionHeader,
                WidgetKind::TrackMap,
                WidgetKind::Standings,
                WidgetKind::Ddu,
                WidgetKind::RadarBars
            ]
        );
        let ddu = profile.widget("ddu-1").unwrap();
        assert_eq!(ddu.rect, LogicalRect::new(960.0, 1116.0, 640.0, 300.0));
    }

    #[test]
    fn presets_fit_every_common_monitor() {
        for monitor in [
            qhd(),
            fhd("a"),
            MonitorKey::new("uw", 3440, 1440),
            MonitorKey::new("4k", 3840, 2160),
            MonitorKey::new("tiny", 800, 600),
        ] {
            for profile in Profile::presets(&monitor) {
                for widget in &profile.widgets {
                    assert!(inside(widget.rect, &monitor), "{} {:?}", widget.id, monitor);
                }
            }
        }
    }

    #[test]
    fn presets_scale_proportionally() {
        let profile = Profile::broadcast(&fhd("a"));
        let ddu = profile.widget("ddu-1").unwrap();
        assert_eq!(ddu.rect, LogicalRect::new(720.0, 837.0, 480.0, 225.0));
    }

    #[test]
    fn minimal_and_endurance_contain_their_widgets() {
        let minimal: Vec<_> = Profile::minimal(&qhd())
            .widgets
            .iter()
            .map(|w| w.kind)
            .collect();
        assert_eq!(
            minimal,
            [WidgetKind::Relative, WidgetKind::Ddu, WidgetKind::RadarBars]
        );
        let endurance = Profile::endurance(&qhd());
        for kind in [
            WidgetKind::FuelCalculator,
            WidgetKind::PitHelper,
            WidgetKind::Standings,
        ] {
            assert!(endurance.widgets.iter().any(|w| w.kind == kind), "{kind:?}");
        }
    }

    #[test]
    fn widget_ids_are_kind_n_and_unique() {
        let mut profile = Profile::new("p");
        let a = profile.add_widget(WidgetKind::Standings, qhd(), None);
        let b = profile.add_widget(WidgetKind::Standings, qhd(), None);
        assert_eq!((a.as_str(), b.as_str()), ("standings-1", "standings-2"));
        profile.remove_widget("standings-1");
        assert_eq!(profile.next_widget_id(WidgetKind::Standings), "standings-1");
    }

    #[test]
    fn normalise_fixes_duplicate_ids_and_ranges() {
        let mut profile = Profile::new("  p ");
        profile.add_widget(WidgetKind::Relative, qhd(), None);
        profile.add_widget(WidgetKind::Relative, qhd(), None);
        profile.widgets[1].id = "relative-1".to_owned();
        profile.widgets[1].scale = 99.0;
        profile.widgets[1].opacity = Some(-1.0);
        profile.widgets[1].update_hz = Some(0);
        profile.widgets[1].rect.width = f64::NAN;
        profile.normalise();
        assert_eq!(profile.name, "p");
        assert_eq!(profile.widgets[0].id, "relative-1");
        assert_eq!(profile.widgets[1].id, "relative-2");
        assert_eq!(profile.widgets[1].scale, 4.0);
        assert_eq!(profile.widgets[1].opacity, Some(0.0));
        assert_eq!(profile.widgets[1].update_hz, Some(1));
        assert_eq!(profile.widgets[1].rect.width, 440.0);
    }

    #[test]
    fn recover_layout_moves_missing_monitor_widgets_to_primary() {
        let mut widgets = vec![WidgetInstance::new(
            "standings-1",
            WidgetKind::Standings,
            MonitorKey::new("gone", 2560, 1440),
            LogicalRect::new(1280.0, 720.0, 560.0, 420.0),
        )];
        let primary = fhd("primary");
        let moved = recover_layout(&mut widgets, std::slice::from_ref(&primary), &primary);
        assert_eq!(moved, ["standings-1"]);
        assert_eq!(widgets[0].monitor, primary);
        assert_eq!(
            widgets[0].rect,
            LogicalRect::new(960.0, 540.0, 560.0, 420.0)
        );
    }

    #[test]
    fn recover_layout_clamps_inside_the_target() {
        let mut widgets = vec![WidgetInstance::new(
            "ddu-1",
            WidgetKind::Ddu,
            MonitorKey::new("gone", 2560, 1440),
            LogicalRect::new(2400.0, 1400.0, 640.0, 300.0),
        )];
        let primary = fhd("primary");
        recover_layout(&mut widgets, std::slice::from_ref(&primary), &primary);
        assert_eq!(
            widgets[0].rect,
            LogicalRect::new(1280.0, 780.0, 640.0, 300.0)
        );
    }

    #[test]
    fn recover_layout_keeps_widgets_on_present_monitors() {
        let left = fhd("left");
        let mut widgets = vec![WidgetInstance::new(
            "flags-1",
            WidgetKind::Flags,
            left.clone(),
            LogicalRect::new(10.0, 10.0, 240.0, 120.0),
        )];
        let moved = recover_layout(
            &mut widgets,
            &[fhd("primary"), left.clone()],
            &fhd("primary"),
        );
        assert!(moved.is_empty());
        assert_eq!(widgets[0].monitor, left);
    }

    #[test]
    fn recover_layout_rescales_on_same_device_with_new_resolution() {
        let mut widgets = vec![WidgetInstance::new(
            "flags-1",
            WidgetKind::Flags,
            MonitorKey::new("main", 2560, 1440),
            LogicalRect::new(1280.0, 0.0, 240.0, 120.0),
        )];
        let main_fhd = fhd("main");
        let primary = fhd("other");
        recover_layout(&mut widgets, &[primary.clone(), main_fhd.clone()], &primary);
        assert_eq!(widgets[0].monitor, main_fhd);
        assert_eq!(widgets[0].rect.x, 960.0);
    }

    #[test]
    fn visibility_session_toggles() {
        let visibility = Visibility {
            practice: false,
            ..Visibility::default()
        };
        assert!(visibility.allows_session(SessionKind::Race));
        assert!(!visibility.allows_session(SessionKind::Practice));
        assert_eq!(
            WidgetKind::GarageCover.default_visibility_mode(),
            VisibilityMode::InGarage
        );
    }
}
