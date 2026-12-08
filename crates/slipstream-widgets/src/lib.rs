//! Slipstream's overlay widgets: GPUI views of `(RaceSnapshot, settings)`.
//!
//! * [`widget`]: the [`Widget`] contract (pure `present` + `render`) and the
//!   [`WidgetView`] entity that hosts a placed widget, decimates updates to
//!   its rate and catches failures (NFR-11).
//! * [`widgets`]: W1-W15, each with its typed settings and schema (EDIT-04).
//! * [`palette`]: the HUD's colour roles, derived from the user's theme.
//! * [`editor`]: layout editor geometry (snap, resize, align, distribute).
//!
//! Widgets hold no racing state and compute no gaps or fuel: everything they
//! show comes from `slipstream-model` (CLAUDE.md).

extern crate gpui_kit as gpui;

pub mod editor;
pub mod hud;
pub mod palette;
pub mod parts;
pub mod rate;
pub mod scope;
pub mod settings;
pub mod visibility;
pub mod widget;
pub mod widgets;

pub use hud::{HudEvent, HudLayer};
pub use palette::HudPalette;
pub use settings::{FieldKind, SettingField, WidgetSettings, read_settings, write_settings};
pub use widget::{
    PresentEnv, Widget, WidgetView, default_hz, model_units, normalised_settings, schema_for,
};
