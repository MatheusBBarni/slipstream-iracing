//! Schema versioning and migrations (PLAT-26).
//!
//! Every file carries a top-level `schema_version` integer. A file without one is version 0
//! (the unversioned pre-release format). Loading runs the file's table through the migration
//! chain one version at a time until it reaches [`CURRENT_SCHEMA_VERSION`], then
//! deserialises it. To add version N+1: bump [`CURRENT_SCHEMA_VERSION`] and add a
//! `vN_to_vN+1` step to each chain.

use toml::{Table, Value};

/// The schema version this build reads and writes.
pub const CURRENT_SCHEMA_VERSION: u32 = 2;

/// Key holding the schema version.
pub const VERSION_KEY: &str = "schema_version";

/// A migration failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MigrationError {
    /// The file was written by a newer Slipstream.
    #[error("schema version {found} is newer than this build supports ({supported})")]
    FutureVersion {
        /// Version in the file.
        found: u32,
        /// [`CURRENT_SCHEMA_VERSION`].
        supported: u32,
    },
    /// `schema_version` is not a non-negative integer.
    #[error("schema_version must be a non-negative integer")]
    InvalidVersion,
    /// A migration step rejected the data.
    #[error("migration from version {from} failed: {reason}")]
    Step {
        /// Version being migrated from.
        from: u32,
        /// Why.
        reason: String,
    },
}

/// Reads `schema_version` (0 when absent).
///
/// # Errors
///
/// [`MigrationError::InvalidVersion`] when it is not a non-negative integer.
pub fn schema_version(table: &Table) -> Result<u32, MigrationError> {
    match table.get(VERSION_KEY) {
        None => Ok(0),
        Some(Value::Integer(v)) => u32::try_from(*v).map_err(|_| MigrationError::InvalidVersion),
        Some(_) => Err(MigrationError::InvalidVersion),
    }
}

/// Migrates an `AppConfig` table from `from_version` to [`CURRENT_SCHEMA_VERSION`].
///
/// # Errors
///
/// [`MigrationError::FutureVersion`] for files from a newer build, or a step failure.
pub fn migrate(table: Table, from_version: u32) -> Result<Table, MigrationError> {
    run_chain(table, from_version, |table, version| match version {
        0 => config_v0_to_v1(table),
        1 => Ok(config_v1_to_v2(table)),
        other => Err(unknown_step(other)),
    })
}

/// Migrates a `Profile` table from `from_version` to [`CURRENT_SCHEMA_VERSION`].
///
/// # Errors
///
/// [`MigrationError::FutureVersion`] for files from a newer build, or a step failure.
pub fn migrate_profile(table: Table, from_version: u32) -> Result<Table, MigrationError> {
    run_chain(table, from_version, |table, version| match version {
        0 => profile_v0_to_v1(table),
        // v2 changed only the app config.
        1 => Ok(table),
        other => Err(unknown_step(other)),
    })
}

fn unknown_step(from: u32) -> MigrationError {
    MigrationError::Step {
        from,
        reason: "no migration defined".to_owned(),
    }
}

fn run_chain(
    mut table: Table,
    from_version: u32,
    step: impl Fn(Table, u32) -> Result<Table, MigrationError>,
) -> Result<Table, MigrationError> {
    if from_version > CURRENT_SCHEMA_VERSION {
        return Err(MigrationError::FutureVersion {
            found: from_version,
            supported: CURRENT_SCHEMA_VERSION,
        });
    }
    for version in from_version..CURRENT_SCHEMA_VERSION {
        table = step(table, version)?;
        table.insert(
            VERSION_KEY.to_owned(),
            Value::Integer(i64::from(version + 1)),
        );
    }
    table.insert(
        VERSION_KEY.to_owned(),
        Value::Integer(i64::from(CURRENT_SCHEMA_VERSION)),
    );
    Ok(table)
}

/// v0 (unversioned pre-release) config:
/// * `units = "metric" | "imperial"` at the top level became the `[units]` table;
/// * `[theme] opacity` was renamed `background_opacity`;
/// * `[theme] font_scale_percent` (75-200) became `font_scale` (0.75-2.0).
fn config_v0_to_v1(mut table: Table) -> Result<Table, MigrationError> {
    let step_error = |reason: &str| MigrationError::Step {
        from: 0,
        reason: reason.to_owned(),
    };
    if let Some(units) = table.remove("units") {
        let units = match units {
            Value::String(system) => {
                let (speed, fuel, temperature) = match system.as_str() {
                    "metric" => ("kph", "litres", "celsius"),
                    "imperial" => ("mph", "gallons", "fahrenheit"),
                    _ => return Err(step_error("units must be \"metric\" or \"imperial\"")),
                };
                let mut new = Table::new();
                new.insert("speed".to_owned(), Value::String(speed.to_owned()));
                new.insert("fuel".to_owned(), Value::String(fuel.to_owned()));
                new.insert(
                    "temperature".to_owned(),
                    Value::String(temperature.to_owned()),
                );
                Value::Table(new)
            }
            // Already in the new shape: keep it.
            table @ Value::Table(_) => table,
            _ => return Err(step_error("units has an unexpected type")),
        };
        table.insert("units".to_owned(), units);
    }
    if let Some(Value::Table(theme)) = table.get_mut("theme") {
        if let Some(opacity) = theme.remove("opacity") {
            theme.insert("background_opacity".to_owned(), opacity);
        }
        if let Some(percent) = theme.remove("font_scale_percent") {
            let scale = match percent {
                Value::Integer(p) => p as f64 / 100.0,
                Value::Float(p) => p / 100.0,
                _ => return Err(step_error("font_scale_percent must be a number")),
            };
            theme.insert("font_scale".to_owned(), Value::Float(scale));
        }
    }
    Ok(table)
}

/// v1 config: the edit-mode shortcut defaulted to Ctrl+Shift+E, which AMD Software already
/// holds on many PCs. A file still carrying that default gets the new one; a shortcut the
/// user picked is kept.
fn config_v1_to_v2(mut table: Table) -> Table {
    const OLD_DEFAULT: &str = "Ctrl+Shift+E";
    if let Some(Value::Table(hotkeys)) = table.get_mut("hotkeys")
        && let Some(Value::String(combo)) = hotkeys.get_mut("toggle_edit_mode")
        && combo.trim().eq_ignore_ascii_case(OLD_DEFAULT)
    {
        *combo = crate::app::DEFAULT_EDIT_MODE_HOTKEY.to_owned();
    }
    table
}

/// v0 profile: widgets used `hidden = true` instead of `enabled = false`.
fn profile_v0_to_v1(mut table: Table) -> Result<Table, MigrationError> {
    if let Some(Value::Array(widgets)) = table.get_mut("widgets") {
        for widget in widgets.iter_mut() {
            if let Value::Table(widget) = widget
                && let Some(hidden) = widget.remove("hidden")
            {
                let Value::Boolean(hidden) = hidden else {
                    return Err(MigrationError::Step {
                        from: 0,
                        reason: "widget 'hidden' must be a boolean".to_owned(),
                    });
                };
                widget.insert("enabled".to_owned(), Value::Boolean(!hidden));
            }
        }
    }
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppConfig, FuelUnit, SpeedUnit};

    const V0_CONFIG: &str = r##"
active_profile = "Sprint"
units = "imperial"

[general]
autostart = true

[theme]
opacity = 0.5
font_scale_percent = 125
accent = "#112233"
"##;

    #[test]
    fn unversioned_file_is_version_zero() {
        let table: Table = toml::from_str(V0_CONFIG).unwrap();
        assert_eq!(schema_version(&table), Ok(0));
    }

    #[test]
    fn v0_config_migrates_to_current() {
        let table: Table = toml::from_str(V0_CONFIG).unwrap();
        let migrated = migrate(table, 0).unwrap();
        let config: AppConfig = migrated.try_into().unwrap();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.active_profile, "Sprint");
        assert!(config.general.autostart);
        assert_eq!(config.units.speed, SpeedUnit::Mph);
        assert_eq!(config.units.fuel, FuelUnit::Gallons);
        assert_eq!(config.theme.background_opacity, 0.5);
        assert_eq!(config.theme.font_scale, 1.25);
        assert_eq!(config.theme.accent.to_string(), "#112233");
    }

    #[test]
    fn v0_profile_migrates_hidden_to_enabled() {
        let table: Table = toml::from_str(
            r#"
name = "Old"
[[widgets]]
id = "flags-1"
kind = "flags"
hidden = true
monitor = { device_id = "d", width = 1920, height = 1080 }
rect = { x = 0.0, y = 0.0, width = 240.0, height = 120.0 }
"#,
        )
        .unwrap();
        let migrated = migrate_profile(table, 0).unwrap();
        let profile: crate::Profile = migrated.try_into().unwrap();
        assert!(!profile.widgets[0].enabled);
    }

    #[test]
    fn current_version_is_unchanged() {
        let mut table = Table::new();
        table.insert(
            VERSION_KEY.to_owned(),
            Value::Integer(i64::from(CURRENT_SCHEMA_VERSION)),
        );
        table.insert("active_profile".to_owned(), Value::String("x".to_owned()));
        assert_eq!(migrate(table.clone(), CURRENT_SCHEMA_VERSION), Ok(table));
    }

    #[test]
    fn v1_old_edit_shortcut_moves_to_the_new_default() {
        let table: Table =
            toml::from_str("schema_version = 1\n[hotkeys]\ntoggle_edit_mode = \"Ctrl+Shift+E\"\n")
                .unwrap();
        let config: AppConfig = migrate(table, 1).unwrap().try_into().unwrap();
        assert_eq!(
            config.hotkeys.toggle_edit_mode,
            crate::app::DEFAULT_EDIT_MODE_HOTKEY
        );
    }

    #[test]
    fn v1_chosen_edit_shortcut_is_kept() {
        for combo in ["Alt+F2", ""] {
            let mut hotkeys = Table::new();
            hotkeys.insert(
                "toggle_edit_mode".to_owned(),
                Value::String(combo.to_owned()),
            );
            let mut table = Table::new();
            table.insert("hotkeys".to_owned(), Value::Table(hotkeys));
            let config: AppConfig = migrate(table, 1).unwrap().try_into().unwrap();
            assert_eq!(config.hotkeys.toggle_edit_mode, combo);
        }
    }

    #[test]
    fn future_version_is_rejected() {
        assert!(matches!(
            migrate(Table::new(), CURRENT_SCHEMA_VERSION + 1),
            Err(MigrationError::FutureVersion { .. })
        ));
    }

    #[test]
    fn invalid_version_is_rejected() {
        let mut table = Table::new();
        table.insert(VERSION_KEY.to_owned(), Value::Integer(-1));
        assert_eq!(schema_version(&table), Err(MigrationError::InvalidVersion));
    }

    #[test]
    fn invalid_v0_units_fail_the_step() {
        let table: Table = toml::from_str("units = \"martian\"").unwrap();
        assert!(matches!(
            migrate(table, 0),
            Err(MigrationError::Step { from: 0, .. })
        ));
    }
}
