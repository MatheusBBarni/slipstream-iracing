//! Versioned TOML configuration: profiles, layouts, theme, hotkeys, migrations and backups.
//!
//! * [`AppConfig`] is `config.toml`: general settings, [`Units`] (PLAT-25), [`Theme`]
//!   (PLAT-24), [`Hotkeys`] (PLAT-30), the active profile and [`AutoSwitchRule`]s (PLAT-21).
//! * [`Profile`] is one layout: [`WidgetInstance`]s placed per monitor in logical pixels
//!   (PLAT-13), opaque DDU definitions and an optional theme override. Presets:
//!   [`Profile::broadcast`], [`Profile::minimal`], [`Profile::endurance`] (EDIT-09).
//! * [`ConfigStore`] reads and writes them under one directory with atomic writes, five
//!   rotating backups, corruption recovery and schema migration (PLAT-26, NFR-13), and
//!   implements profile operations and layout sharing (PLAT-20, EDIT-10).
//! * Pure helpers: [`recover_layout`] (PLAT-15), [`select_profile`] (PLAT-21) and
//!   [`History`] for undo/redo (EDIT-06).
//!
//! This crate has no UI and no network access.

mod app;
mod colour;
mod error;
mod history;
pub mod migrate;
mod profile;
mod store;

pub use app::{
    AppConfig, AutoSwitchRule, CORNER_RADIUS_RANGE, DEFAULT_EDIT_MODE_HOTKEY, FONT_SCALE_RANGE,
    FuelUnit, General, Hotkeys, Palette, SessionKind, SpeedUnit, StreamBackground, StreamCanvas,
    TemperatureUnit, TextTone, Theme, Units, UpdateChannel, select_profile,
};
pub use colour::{HexColour, HexColourError};
pub use error::ConfigError;
pub use history::{HISTORY_LIMIT, History};
pub use migrate::{CURRENT_SCHEMA_VERSION, MigrationError, migrate};
pub use profile::{
    BROADCAST, ENDURANCE, LogicalRect, MAX_PROFILE_NAME_LEN, MAX_WIDGET_HZ, MINIMAL, MonitorKey,
    Profile, SCALE_RANGE, Visibility, VisibilityMode, WidgetInstance, WidgetKind, recover_layout,
};
pub use store::{
    ConfigStore, LAYOUT_EXTENSION, LAYOUT_FORMAT, LoadNotice, Loaded, MAX_BACKUPS, MAX_FILE_SIZE,
    SharedLayout, profile_file_stem, profile_from_toml, profile_to_toml, validate_profile_name,
};
