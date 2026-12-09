//! Global application settings (`config.toml`): general, units, theme, hotkeys, auto-switch.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::colour::HexColour;
use crate::migrate::CURRENT_SCHEMA_VERSION;

/// The whole of `config.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct AppConfig {
    /// Schema version of the file (PLAT-26). Always [`CURRENT_SCHEMA_VERSION`] after load.
    pub schema_version: u32,
    /// Name of the active profile.
    pub active_profile: String,
    /// iRacing customer ids of friends, as strings. Stored locally only and never logged or
    /// sent anywhere (NFR-24).
    pub friends: Vec<String>,
    /// General settings.
    pub general: General,
    /// Units (PLAT-25).
    pub units: Units,
    /// Global theme (PLAT-24).
    pub theme: Theme,
    /// Global hotkeys (PLAT-30).
    pub hotkeys: Hotkeys,
    /// Profile auto-switch rules (PLAT-21).
    pub auto_switch: Vec<AutoSwitchRule>,
    /// Stream canvas for OBS capture (STR-01, STR-02).
    pub stream: StreamCanvas,
    /// The app version whose release notes the user has seen (PKG-09).
    /// `None` on a fresh install, which shows no notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_version: Option<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            active_profile: crate::profile::BROADCAST.to_owned(),
            friends: Vec::new(),
            general: General::default(),
            units: Units::default(),
            theme: Theme::default(),
            hotkeys: Hotkeys::default(),
            auto_switch: Vec::new(),
            stream: StreamCanvas::default(),
            last_seen_version: None,
        }
    }
}

impl AppConfig {
    /// Clamps out-of-range values (theme ranges, NaN) in place. Called after every load.
    pub fn normalise(&mut self) {
        self.theme = self.theme.normalised();
        self.friends.retain(|id| !id.trim().is_empty());
        if self
            .stream
            .profile
            .as_ref()
            .is_some_and(|name| name.trim().is_empty())
        {
            self.stream.profile = None;
        }
    }
}

/// Release channel for updates (PKG-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    /// Tested releases.
    #[default]
    Stable,
    /// Pre-releases, for beta drivers.
    Beta,
}

impl UpdateChannel {
    /// The channel name the update feed uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }
}

/// What fills the stream canvas behind the widgets (STR-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamBackground {
    /// A solid colour for OBS to key out. The default, because OBS Window
    /// Capture of per-pixel transparent windows is unreliable on some
    /// drivers (PRD "Streaming").
    #[default]
    ChromaKey,
    /// Per-pixel transparency.
    Transparent,
}

/// The stream canvas: a normal (not topmost, not click-through) window that
/// OBS captures with Window Capture (STR-01). It can show a different profile
/// from the driver's screen (STR-02).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct StreamCanvas {
    /// The window is open.
    pub enabled: bool,
    /// Profile to show; `None` follows the active profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Background.
    pub background: StreamBackground,
    /// Key colour when the background is [`StreamBackground::ChromaKey`].
    pub chroma: HexColour,
}

impl StreamCanvas {
    /// Logical size of the canvas (STR-01).
    pub const SIZE: (f64, f64) = (1920.0, 1080.0);
}

impl Default for StreamCanvas {
    fn default() -> Self {
        Self {
            enabled: false,
            profile: None,
            background: StreamBackground::ChromaKey,
            chroma: HexColour::new(0x00, 0xB1, 0x40),
        }
    }
}

/// General settings (Settings > General).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct General {
    /// Start with Windows (opt-in, PLAT-32).
    pub autostart: bool,
    /// Start minimised to the tray.
    pub start_minimised: bool,
    /// Closing the settings window keeps the app in the tray.
    pub close_to_tray: bool,
    /// Check for updates (opt-out, NFR-21).
    pub update_check: bool,
    /// Send crash reports (opt-in, NFR-21).
    pub crash_reports: bool,
    /// Start with all widgets off and the default theme (PLAT-33).
    pub safe_mode: bool,
    /// Hide overlays while the car is in the garage (PLAT-02).
    pub hide_in_garage: bool,
    /// Which releases the update check offers (PKG-03).
    pub update_channel: UpdateChannel,
}

impl Default for General {
    fn default() -> Self {
        Self {
            autostart: false,
            start_minimised: false,
            close_to_tray: true,
            update_check: true,
            crash_reports: false,
            safe_mode: false,
            hide_in_garage: true,
            update_channel: UpdateChannel::Stable,
        }
    }
}

/// Speed unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedUnit {
    /// km/h.
    #[default]
    Kph,
    /// mph.
    Mph,
}

impl SpeedUnit {
    /// Converts from the SDK's metres per second.
    #[must_use]
    pub fn from_mps(self, mps: f64) -> f64 {
        match self {
            Self::Kph => mps * 3.6,
            Self::Mph => mps * 2.236_936_292_054_402,
        }
    }

    /// Unit label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Kph => "km/h",
            Self::Mph => "mph",
        }
    }
}

/// Fuel unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FuelUnit {
    /// Litres.
    #[default]
    Litres,
    /// US gallons.
    Gallons,
}

impl FuelUnit {
    /// Converts from the SDK's litres.
    #[must_use]
    pub fn from_litres(self, litres: f64) -> f64 {
        match self {
            Self::Litres => litres,
            Self::Gallons => litres / 3.785_411_784,
        }
    }

    /// Unit label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Litres => "L",
            Self::Gallons => "gal",
        }
    }
}

/// Temperature unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemperatureUnit {
    /// Degrees Celsius.
    #[default]
    Celsius,
    /// Degrees Fahrenheit.
    Fahrenheit,
}

impl TemperatureUnit {
    /// Converts from the SDK's degrees Celsius.
    #[must_use]
    pub fn from_celsius(self, celsius: f64) -> f64 {
        match self {
            Self::Celsius => celsius,
            Self::Fahrenheit => celsius * 9.0 / 5.0 + 32.0,
        }
    }

    /// Unit label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Celsius => "°C",
            Self::Fahrenheit => "°F",
        }
    }
}

/// Display units (PLAT-25). Global, overridable per widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Units {
    /// Speed.
    pub speed: SpeedUnit,
    /// Fuel.
    pub fuel: FuelUnit,
    /// Temperature.
    pub temperature: TemperatureUnit,
}

impl Units {
    /// km/h, litres, Celsius.
    #[must_use]
    pub fn metric() -> Self {
        Self::default()
    }

    /// mph, US gallons, Fahrenheit.
    #[must_use]
    pub fn imperial() -> Self {
        Self {
            speed: SpeedUnit::Mph,
            fuel: FuelUnit::Gallons,
            temperature: TemperatureUnit::Fahrenheit,
        }
    }
}

/// Text tone over the overlay background.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextTone {
    /// Light text on dark backgrounds.
    #[default]
    Light,
    /// Dark text on light backgrounds.
    Dark,
}

/// Colour palette for semantic colours (NFR-31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Palette {
    /// Standard red/green/amber.
    #[default]
    Standard,
    /// Red-green deficiency (green-weak).
    Deuteranopia,
    /// Red-green deficiency (red-weak).
    Protanopia,
    /// Blue-yellow deficiency.
    Tritanopia,
}

/// Font scale range (NFR-32).
pub const FONT_SCALE_RANGE: std::ops::RangeInclusive<f64> = 0.75..=2.0;
/// Corner radius range, in logical pixels.
pub const CORNER_RADIUS_RANGE: std::ops::RangeInclusive<f64> = 0.0..=32.0;

/// Global theme (PLAT-24). A profile can override it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Theme {
    /// Font scale, clamped to [`FONT_SCALE_RANGE`].
    pub font_scale: f64,
    /// Widget background opacity, clamped to `0.0..=1.0`.
    pub background_opacity: f64,
    /// Corner radius in logical pixels, clamped to [`CORNER_RADIUS_RANGE`].
    pub corner_radius: f64,
    /// Accent colour.
    pub accent: HexColour,
    /// Player row / dot highlight.
    pub player_highlight: HexColour,
    /// Friend highlight.
    pub friend_highlight: HexColour,
    /// Text tone.
    pub text: TextTone,
    /// Semantic colour palette.
    pub palette: Palette,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            font_scale: 1.0,
            background_opacity: 0.8,
            corner_radius: 6.0,
            accent: HexColour::new(0x2F, 0x80, 0xED),
            player_highlight: HexColour::new(0xF2, 0xC9, 0x4C),
            friend_highlight: HexColour::new(0x27, 0xAE, 0x60),
            text: TextTone::Light,
            palette: Palette::Standard,
        }
    }
}

impl Theme {
    /// A copy with every number clamped into range; NaN becomes the default.
    #[must_use]
    pub fn normalised(self) -> Self {
        let defaults = Self::default();
        let clamp = |value: f64, range: std::ops::RangeInclusive<f64>, default: f64| {
            if value.is_nan() {
                default
            } else {
                value.clamp(*range.start(), *range.end())
            }
        };
        Self {
            font_scale: clamp(self.font_scale, FONT_SCALE_RANGE, defaults.font_scale),
            background_opacity: clamp(
                self.background_opacity,
                0.0..=1.0,
                defaults.background_opacity,
            ),
            corner_radius: clamp(
                self.corner_radius,
                CORNER_RADIUS_RANGE,
                defaults.corner_radius,
            ),
            ..self
        }
    }
}

/// Global hotkeys (PLAT-30), as accelerator strings such as `Ctrl+Shift+O`. An empty string
/// means unbound. The app parses and registers them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Hotkeys {
    /// Show or hide all overlays.
    pub toggle_overlays: String,
    /// Enter or leave edit mode.
    pub toggle_edit_mode: String,
    /// Switch to the next profile.
    pub cycle_profile: String,
    /// Per-widget toggles, keyed by widget instance id (e.g. `standings-1`).
    pub widgets: BTreeMap<String, String>,
}

/// Default edit-mode shortcut (PLAT-30). It was Ctrl+Shift+E until schema v2, but AMD Software
/// binds that to "start recording", so registration failed on many Radeon PCs.
pub const DEFAULT_EDIT_MODE_HOTKEY: &str = "Ctrl+Alt+Shift+E";

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            toggle_overlays: "Ctrl+Shift+O".to_owned(),
            toggle_edit_mode: DEFAULT_EDIT_MODE_HOTKEY.to_owned(),
            cycle_profile: "Ctrl+Shift+P".to_owned(),
            widgets: BTreeMap::new(),
        }
    }
}

/// iRacing session type, as used by per-session visibility (PLAT-03) and auto-switch rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    /// Race.
    Race,
    /// Lone (solo) qualifying.
    LoneQualify,
    /// Open qualifying.
    OpenQualify,
    /// Practice (and warmup).
    Practice,
    /// Offline testing.
    OfflineTesting,
}

impl SessionKind {
    /// Maps the session YAML `SessionType` string. Warmup counts as practice; unknown types
    /// give `None`.
    #[must_use]
    pub fn from_sdk(session_type: &str) -> Option<Self> {
        let normalised = session_type.trim().to_ascii_lowercase();
        Some(match normalised.as_str() {
            "race" => Self::Race,
            "lone qualify" => Self::LoneQualify,
            "open qualify" => Self::OpenQualify,
            "practice" | "warmup" => Self::Practice,
            "offline testing" => Self::OfflineTesting,
            _ => return None,
        })
    }
}

/// Picks a profile by session type, car or car class (PLAT-21). Every criterion that is set
/// must match; unset criteria match anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AutoSwitchRule {
    /// Session type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_type: Option<SessionKind>,
    /// SDK `CarPath`, compared case-insensitively.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_path: Option<String>,
    /// Car class short name, compared case-insensitively.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_class: Option<String>,
    /// Profile to activate.
    pub profile: String,
}

impl AutoSwitchRule {
    /// A rule with no criteria (matches everything) for `profile`.
    #[must_use]
    pub fn new(profile: impl Into<String>) -> Self {
        Self {
            session_type: None,
            car_path: None,
            car_class: None,
            profile: profile.into(),
        }
    }

    /// Requires a session type.
    #[must_use]
    pub fn with_session(mut self, session: SessionKind) -> Self {
        self.session_type = Some(session);
        self
    }

    /// Requires a car.
    #[must_use]
    pub fn with_car(mut self, car_path: impl Into<String>) -> Self {
        self.car_path = Some(car_path.into());
        self
    }

    /// Requires a car class.
    #[must_use]
    pub fn with_class(mut self, car_class: impl Into<String>) -> Self {
        self.car_class = Some(car_class.into());
        self
    }

    /// The number of criteria if the rule matches, else `None`.
    fn specificity(
        &self,
        session: Option<SessionKind>,
        car_path: Option<&str>,
        car_class: Option<&str>,
    ) -> Option<usize> {
        fn text_matches(want: Option<&String>, have: Option<&str>) -> Option<usize> {
            match (want, have) {
                (None, _) => Some(0),
                (Some(want), Some(have)) if want.trim().eq_ignore_ascii_case(have.trim()) => {
                    Some(1)
                }
                (Some(_), _) => None,
            }
        }
        let session_score = match (self.session_type, session) {
            (None, _) => 0,
            (Some(want), Some(have)) if want == have => 1,
            (Some(_), _) => return None,
        };
        Some(
            session_score
                + text_matches(self.car_path.as_ref(), car_path)?
                + text_matches(self.car_class.as_ref(), car_class)?,
        )
    }
}

/// Chooses the profile for the current session (PLAT-21): among matching rules the most
/// specific (most criteria set) wins, and ties go to the earliest rule. A rule with no
/// criteria is a catch-all. Returns `None` when no rule matches; the caller should then keep
/// the active profile, and should check that the returned profile exists.
#[must_use]
pub fn select_profile<'a>(
    rules: &'a [AutoSwitchRule],
    session: Option<SessionKind>,
    car_path: Option<&str>,
    car_class: Option<&str>,
) -> Option<&'a str> {
    let mut best: Option<(usize, &AutoSwitchRule)> = None;
    for rule in rules {
        if let Some(score) = rule.specificity(session, car_path, car_class)
            && best.is_none_or(|(best_score, _)| score > best_score)
        {
            best = Some((score, rule));
        }
    }
    best.map(|(_, rule)| rule.profile.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Vec<AutoSwitchRule> {
        vec![
            AutoSwitchRule::new("Fallback"),
            AutoSwitchRule::new("Endurance").with_class("GT3"),
            AutoSwitchRule::new("Sprint")
                .with_session(SessionKind::Race)
                .with_car("mx5 mx52016"),
            AutoSwitchRule::new("Quali").with_session(SessionKind::LoneQualify),
        ]
    }

    #[test]
    fn most_specific_rule_wins() {
        let rules = rules();
        assert_eq!(
            select_profile(&rules, Some(SessionKind::Race), Some("MX5 MX52016"), None),
            Some("Sprint")
        );
    }

    #[test]
    fn single_criterion_rule_matches() {
        let rules = rules();
        assert_eq!(
            select_profile(
                &rules,
                Some(SessionKind::Practice),
                Some("bmwm4gt3"),
                Some("gt3")
            ),
            Some("Endurance")
        );
    }

    #[test]
    fn catch_all_applies_when_nothing_else_matches() {
        let rules = rules();
        assert_eq!(
            select_profile(
                &rules,
                Some(SessionKind::Practice),
                Some("mx5 mx52016"),
                None
            ),
            Some("Fallback")
        );
    }

    #[test]
    fn ties_go_to_the_earliest_rule() {
        let rules = vec![
            AutoSwitchRule::new("A").with_class("GT3"),
            AutoSwitchRule::new("B").with_session(SessionKind::Race),
        ];
        assert_eq!(
            select_profile(&rules, Some(SessionKind::Race), None, Some("GT3")),
            Some("A")
        );
    }

    #[test]
    fn no_rules_no_match() {
        assert_eq!(
            select_profile(&[], Some(SessionKind::Race), None, None),
            None
        );
        let rules = vec![AutoSwitchRule::new("A").with_session(SessionKind::Race)];
        assert_eq!(select_profile(&rules, None, None, None), None);
    }

    #[test]
    fn theme_normalisation_clamps_and_replaces_nan() {
        let theme = Theme {
            font_scale: 5.0,
            background_opacity: f64::NAN,
            corner_radius: -3.0,
            ..Theme::default()
        }
        .normalised();
        assert_eq!(theme.font_scale, 2.0);
        assert_eq!(theme.background_opacity, 0.8);
        assert_eq!(theme.corner_radius, 0.0);
    }

    #[test]
    fn unit_conversions() {
        assert!((SpeedUnit::Kph.from_mps(10.0) - 36.0).abs() < 1e-9);
        assert!((SpeedUnit::Mph.from_mps(44.704) - 100.0).abs() < 1e-6);
        assert!((FuelUnit::Gallons.from_litres(3.785_411_784) - 1.0).abs() < 1e-12);
        assert!((TemperatureUnit::Fahrenheit.from_celsius(100.0) - 212.0).abs() < 1e-9);
    }

    #[test]
    fn session_kind_from_sdk_strings() {
        assert_eq!(
            SessionKind::from_sdk("Lone Qualify"),
            Some(SessionKind::LoneQualify)
        );
        assert_eq!(SessionKind::from_sdk("Warmup"), Some(SessionKind::Practice));
        assert_eq!(
            SessionKind::from_sdk("Offline Testing"),
            Some(SessionKind::OfflineTesting)
        );
        assert_eq!(SessionKind::from_sdk("Heat"), None);
    }
}
