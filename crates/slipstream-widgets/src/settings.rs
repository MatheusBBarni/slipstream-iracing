//! Widget settings schemas (EDIT-04).
//!
//! Each widget owns a typed settings struct and a static schema describing
//! its fields. The layout editor's inspector is generated from the schema, and
//! profiles store the settings as an opaque TOML table
//! ([`slipstream_config::WidgetInstance::settings`]).
//!
//! Reading is lenient: a key with a wrong type or an out-of-range value falls
//! back to its default instead of discarding the widget's other settings, so a
//! hand-edited profile never stops a widget from rendering.

use serde::Serialize;
use serde::de::DeserializeOwned;

/// One option of a [`FieldKind::Choice`] or [`FieldKind::Columns`] field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChoiceOption {
    /// Serialised value.
    pub value: &'static str,
    /// Label in the inspector.
    pub label: &'static str,
}

impl ChoiceOption {
    /// Creates an option.
    #[must_use]
    pub const fn new(value: &'static str, label: &'static str) -> Self {
        Self { value, label }
    }
}

/// The control the inspector shows for a field.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum FieldKind {
    /// A switch.
    Toggle,
    /// A whole number in `min..=max`.
    Integer { min: i64, max: i64, step: i64 },
    /// A number in `min..=max`.
    Number { min: f64, max: f64, step: f64 },
    /// One of a small set of values.
    Choice(&'static [ChoiceOption]),
    /// An ordered subset of the options (e.g. standings columns).
    Columns(&'static [ChoiceOption]),
    /// Free text.
    Text,
    /// A local image file path.
    ImagePath,
    /// A `#RRGGBB` colour; empty uses the theme colour.
    Colour,
}

/// One field of a widget's settings.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct SettingField {
    /// TOML key.
    pub key: &'static str,
    /// Label in the inspector (sentence case).
    pub label: &'static str,
    /// Optional help shown under the control.
    pub help: &'static str,
    /// Control.
    pub kind: FieldKind,
}

impl SettingField {
    /// Creates a field without help text.
    #[must_use]
    pub const fn new(key: &'static str, label: &'static str, kind: FieldKind) -> Self {
        Self {
            key,
            label,
            help: "",
            kind,
        }
    }

    /// Adds help text.
    #[must_use]
    pub const fn with_help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }
}

/// A widget's typed settings.
pub trait WidgetSettings:
    Default + Clone + PartialEq + Serialize + DeserializeOwned + 'static
{
    /// The fields the inspector shows, in order.
    fn schema() -> &'static [SettingField];

    /// Clamps values into range after reading.
    fn normalise(&mut self) {}
}

/// Problems found while reading a settings table. Keys are listed, values are
/// not (they may contain user text).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsIssues {
    /// Keys whose value could not be read and fell back to the default.
    pub rejected: Vec<String>,
}

impl SettingsIssues {
    /// True when every key was read.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rejected.is_empty()
    }
}

/// Reads settings from a profile table, falling back per key.
#[must_use]
pub fn read_settings<T: WidgetSettings>(table: &toml::Table) -> (T, SettingsIssues) {
    let mut issues = SettingsIssues::default();
    let mut settings = match toml::Value::Table(table.clone()).try_into::<T>() {
        Ok(settings) => settings,
        Err(_) => {
            // Merge key by key onto the defaults, dropping keys that fail.
            let mut merged = write_settings(&T::default());
            for (key, value) in table {
                let mut candidate = merged.clone();
                candidate.insert(key.clone(), value.clone());
                if toml::Value::Table(candidate.clone())
                    .try_into::<T>()
                    .is_ok()
                {
                    merged = candidate;
                } else {
                    issues.rejected.push(key.clone());
                }
            }
            toml::Value::Table(merged)
                .try_into::<T>()
                .unwrap_or_default()
        }
    };
    settings.normalise();
    (settings, issues)
}

/// Writes settings to a profile table.
#[must_use]
pub fn write_settings<T: WidgetSettings>(settings: &T) -> toml::Table {
    match toml::Value::try_from(settings) {
        Ok(toml::Value::Table(table)) => table,
        _ => toml::Table::new(),
    }
}

/// Clamps an integer setting.
pub(crate) fn clamp_u32(value: &mut u32, min: u32, max: u32) {
    *value = (*value).clamp(min, max);
}

/// Clamps a float setting; NaN becomes `default`.
pub(crate) fn clamp_f32(value: &mut f32, min: f32, max: f32, default: f32) {
    *value = if value.is_nan() {
        default
    } else {
        value.clamp(min, max)
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Sample {
        rows: u32,
        show_header: bool,
    }

    impl Default for Sample {
        fn default() -> Self {
            Self {
                rows: 3,
                show_header: true,
            }
        }
    }

    impl WidgetSettings for Sample {
        fn schema() -> &'static [SettingField] {
            const FIELDS: &[SettingField] = &[
                SettingField::new(
                    "rows",
                    "Rows",
                    FieldKind::Integer {
                        min: 1,
                        max: 10,
                        step: 1,
                    },
                ),
                SettingField::new("show_header", "Show header", FieldKind::Toggle),
            ];
            FIELDS
        }

        fn normalise(&mut self) {
            clamp_u32(&mut self.rows, 1, 10);
        }
    }

    #[test]
    fn a_bad_key_falls_back_without_losing_the_others() {
        let table: toml::Table = toml::from_str("rows = \"many\"\nshow_header = false").unwrap();
        let (settings, issues) = read_settings::<Sample>(&table);
        assert_eq!(settings.rows, 3);
        assert!(!settings.show_header);
        assert_eq!(issues.rejected, vec!["rows".to_owned()]);
    }

    #[test]
    fn values_are_clamped_and_round_trip() {
        let table: toml::Table = toml::from_str("rows = 99").unwrap();
        let (settings, issues) = read_settings::<Sample>(&table);
        assert!(issues.is_empty());
        assert_eq!(settings.rows, 10);
        let (again, _) = read_settings::<Sample>(&write_settings(&settings));
        assert_eq!(again, settings);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let table: toml::Table = toml::from_str("legacy = 1").unwrap();
        let (settings, issues) = read_settings::<Sample>(&table);
        assert_eq!(settings, Sample::default());
        assert!(issues.is_empty());
    }
}
