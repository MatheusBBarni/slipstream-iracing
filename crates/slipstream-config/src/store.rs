//! On-disk store: atomic writes, rotating backups, corruption recovery (PLAT-26, NFR-13),
//! profile operations (PLAT-20) and layout sharing (EDIT-10).
//!
//! Layout under the root directory (the app passes `%APPDATA%\Slipstream`):
//!
//! ```text
//! config.toml                      AppConfig
//! profiles/<file stem>.toml        one Profile each (see profile_file_stem)
//! backups/config-<1..5>.toml       previous versions of config.toml, 1 = newest
//! backups/profile-<stem>-<1..5>.toml
//! backups/<prefix>-corrupt.toml    the last file that failed to load, kept for diagnosis
//! backups/profile-<stem>-deleted.toml   the last deleted copy of a profile
//! ```

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use toml::Table;

use crate::app::{AppConfig, Theme};
use crate::error::ConfigError;
use crate::migrate::{
    CURRENT_SCHEMA_VERSION, MigrationError, VERSION_KEY, migrate, migrate_profile, schema_version,
};
use crate::profile::{MAX_PROFILE_NAME_LEN, MonitorKey, Profile};

/// Backups kept per file (PLAT-26).
pub const MAX_BACKUPS: usize = 5;
/// Largest file the store will read (config, profile or import).
pub const MAX_FILE_SIZE: u64 = 4 * 1024 * 1024;
/// `format` value of a shared layout file.
pub const LAYOUT_FORMAT: &str = "slipstream-layout";
/// File extension of a shared layout.
pub const LAYOUT_EXTENSION: &str = "slip.toml";

const CONFIG_FILE: &str = "config.toml";
const CONFIG_PREFIX: &str = "config";
const PROFILES_DIR: &str = "profiles";
const BACKUPS_DIR: &str = "backups";

/// Something the user should be told about after a load (NFR-13).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadNotice {
    /// The file used an older schema and was migrated and re-saved; the old file is the
    /// newest backup.
    Migrated {
        /// The migrated file.
        path: PathBuf,
        /// Old version.
        from: u32,
        /// New version.
        to: u32,
    },
    /// The file was corrupt; it was moved to `corrupt` and the newest good backup at
    /// `path` was restored.
    RecoveredFromBackup {
        /// The backup that was restored.
        path: PathBuf,
        /// Where the corrupt file was moved.
        corrupt: PathBuf,
        /// Why the file was rejected.
        reason: String,
    },
    /// `config.toml` was corrupt and no backup could be read: defaults are in use.
    ResetToDefaults {
        /// Where the corrupt file was moved.
        corrupt: PathBuf,
        /// Why the file was rejected.
        reason: String,
    },
    /// A profile file was corrupt and no backup could be read: the profile was not loaded.
    ProfileDropped {
        /// Where the corrupt file was moved.
        corrupt: PathBuf,
        /// Why the file was rejected.
        reason: String,
    },
}

/// A loaded value and the notices to show the user.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Loaded<T> {
    /// The value.
    pub value: T,
    /// Notices, in the order they happened.
    pub notices: Vec<LoadNotice>,
}

/// A file format handled by the store.
trait Document: Sized + DeserializeOwned {
    fn migrate(table: Table, from: u32) -> Result<Table, MigrationError>;
    fn normalise(&mut self);
    fn encode(&self) -> Result<String, ConfigError>;

    /// Parses, migrates, deserialises and normalises. Returns the value and the version the
    /// text was written with.
    fn decode(text: &str) -> Result<(Self, u32), String> {
        let table: Table = toml::from_str(text).map_err(|e| e.to_string())?;
        let version = schema_version(&table).map_err(|e| e.to_string())?;
        let table = Self::migrate(table, version).map_err(|e| e.to_string())?;
        let mut value: Self = table
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        value.normalise();
        Ok((value, version))
    }
}

impl Document for AppConfig {
    fn migrate(table: Table, from: u32) -> Result<Table, MigrationError> {
        migrate(table, from)
    }

    fn normalise(&mut self) {
        AppConfig::normalise(self);
    }

    fn encode(&self) -> Result<String, ConfigError> {
        let mut current = self.clone();
        current.schema_version = CURRENT_SCHEMA_VERSION;
        Ok(toml::to_string(&current)?)
    }
}

#[derive(Serialize)]
struct ProfileDocument<'a> {
    schema_version: u32,
    #[serde(flatten)]
    profile: &'a Profile,
}

impl Document for Profile {
    fn migrate(table: Table, from: u32) -> Result<Table, MigrationError> {
        migrate_profile(table, from)
    }

    fn normalise(&mut self) {
        Profile::normalise(self);
    }

    fn encode(&self) -> Result<String, ConfigError> {
        profile_to_toml(self)
    }
}

/// Serialises a profile as a standalone, versioned `.toml` document (PLAT-20 export).
///
/// # Errors
///
/// [`ConfigError::Serialise`] if TOML serialisation fails.
pub fn profile_to_toml(profile: &Profile) -> Result<String, ConfigError> {
    Ok(toml::to_string(&ProfileDocument {
        schema_version: CURRENT_SCHEMA_VERSION,
        profile,
    })?)
}

/// Parses a standalone profile document, migrating it if needed.
///
/// # Errors
///
/// [`ConfigError::Malformed`] if the text is not a valid profile.
pub fn profile_from_toml(text: &str) -> Result<Profile, ConfigError> {
    Profile::decode(text)
        .map(|(profile, _)| profile)
        .map_err(ConfigError::Malformed)
}

/// A shared layout (`.slip.toml`, EDIT-10): one profile with its DDU definitions, plus the
/// theme it was designed with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SharedLayout {
    /// Always [`LAYOUT_FORMAT`].
    pub format: String,
    /// Schema version.
    pub schema_version: u32,
    /// The theme (the profile's override, or the global theme at export time).
    pub theme: Theme,
    /// The profile, including its DDU definitions.
    pub profile: Profile,
}

impl SharedLayout {
    /// Packages `profile` with its theme override, or `global_theme` if it has none.
    #[must_use]
    pub fn from_profile(profile: &Profile, global_theme: &Theme) -> Self {
        Self {
            format: LAYOUT_FORMAT.to_owned(),
            schema_version: CURRENT_SCHEMA_VERSION,
            theme: profile.theme_override.unwrap_or(*global_theme),
            profile: profile.clone(),
        }
    }

    /// Serialises the layout.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Serialise`] if TOML serialisation fails.
    pub fn to_toml_string(&self) -> Result<String, ConfigError> {
        Ok(toml::to_string(self)?)
    }

    /// Parses a layout, checking its format marker and migrating the profile.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NotALayout`] without the format marker, [`ConfigError::Migration`]
    /// for a newer schema, [`ConfigError::Malformed`] otherwise.
    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        let mut table: Table =
            toml::from_str(text).map_err(|e| ConfigError::Malformed(e.to_string()))?;
        if table.get("format").and_then(toml::Value::as_str) != Some(LAYOUT_FORMAT) {
            return Err(ConfigError::NotALayout);
        }
        let version = schema_version(&table)?;
        if let Some(toml::Value::Table(profile)) = table.remove("profile") {
            let migrated = migrate_profile(profile, version)?;
            table.insert("profile".to_owned(), toml::Value::Table(migrated));
        }
        table.insert(
            VERSION_KEY.to_owned(),
            toml::Value::Integer(i64::from(CURRENT_SCHEMA_VERSION)),
        );
        let mut layout: Self = table
            .try_into()
            .map_err(|e: toml::de::Error| ConfigError::Malformed(e.to_string()))?;
        layout.theme = layout.theme.normalised();
        layout.profile.normalise();
        Ok(layout)
    }

    /// The profile with the layout's theme as its override.
    #[must_use]
    pub fn into_profile(self) -> Profile {
        let mut profile = self.profile;
        profile.theme_override = Some(self.theme);
        profile
    }
}

/// The file stem a profile is stored under: lowercase ASCII letters, digits, `-` and `_`,
/// spaces as `-`, anything else as `_`, at most 64 characters. Windows device names get a
/// `_` prefix. Two names with the same stem cannot coexist.
#[must_use]
pub fn profile_file_stem(name: &str) -> String {
    let mut stem: String = name
        .trim()
        .chars()
        .take(MAX_PROFILE_NAME_LEN)
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '-' | '_' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            ' ' => '-',
            _ => '_',
        })
        .collect();
    if stem.is_empty() {
        stem = "profile".to_owned();
    }
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let is_port = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()))
    };
    if RESERVED.contains(&stem.as_str()) || is_port("com") || is_port("lpt") {
        stem.insert(0, '_');
    }
    stem
}

/// Checks a profile name and returns it trimmed.
///
/// # Errors
///
/// [`ConfigError::InvalidProfileName`] if it is empty, longer than 64 characters or contains
/// control characters.
pub fn validate_profile_name(name: &str) -> Result<String, ConfigError> {
    let trimmed = name.trim();
    let invalid = |reason| ConfigError::InvalidProfileName {
        name: name.to_owned(),
        reason,
    };
    if trimmed.is_empty() {
        return Err(invalid("the name is empty"));
    }
    if trimmed.chars().count() > MAX_PROFILE_NAME_LEN {
        return Err(invalid("the name is longer than 64 characters"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(invalid("the name contains control characters"));
    }
    Ok(trimmed.to_owned())
}

/// The configuration store rooted at one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigStore {
    root: PathBuf,
}

enum Outcome<T> {
    Absent,
    Loaded(T),
    Unrecoverable { corrupt: PathBuf, reason: String },
}

impl ConfigStore {
    /// Opens (and creates if needed) the store at `root`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Io`] if the directories cannot be created.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, ConfigError> {
        let store = Self { root: root.into() };
        for dir in [
            store.root.clone(),
            store.profiles_dir(),
            store.backups_dir(),
        ] {
            fs::create_dir_all(&dir).map_err(|e| ConfigError::io(&dir, e))?;
        }
        Ok(store)
    }

    /// The root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path of `config.toml`.
    #[must_use]
    pub fn config_path(&self) -> PathBuf {
        self.root.join(CONFIG_FILE)
    }

    /// The profiles directory.
    #[must_use]
    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join(PROFILES_DIR)
    }

    /// The backups directory.
    #[must_use]
    pub fn backups_dir(&self) -> PathBuf {
        self.root.join(BACKUPS_DIR)
    }

    /// Path of the file for the profile `name`.
    #[must_use]
    pub fn profile_path(&self, name: &str) -> PathBuf {
        self.profiles_dir()
            .join(format!("{}.toml", profile_file_stem(name)))
    }

    /// Path of backup `n` (1 = newest) for `prefix` (`config` or `profile-<stem>`).
    #[must_use]
    pub fn backup_path(&self, prefix: &str, n: usize) -> PathBuf {
        self.backups_dir().join(format!("{prefix}-{n}.toml"))
    }

    // -----------------------------------------------------------------------------------------
    // AppConfig
    // -----------------------------------------------------------------------------------------

    /// Loads `config.toml`. A missing file gives defaults. A corrupt file is moved aside and
    /// the newest backup that loads is restored; if none does, defaults are used. Either
    /// case adds a [`LoadNotice`]. Older schemas are migrated and re-saved.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Io`] when the file system fails (not for corrupt content).
    pub fn load_config(&self) -> Result<Loaded<AppConfig>, ConfigError> {
        let mut notices = Vec::new();
        let value = match self.load_document(&self.config_path(), CONFIG_PREFIX, &mut notices)? {
            Outcome::Loaded(config) => config,
            Outcome::Absent => AppConfig::default(),
            Outcome::Unrecoverable { corrupt, reason } => {
                // The reason can quote the file, friends' customer IDs included (NFR-24):
                // it travels in the notice and must never be logged, here or by the caller.
                tracing::warn!(?corrupt, "config unreadable, using defaults");
                notices.push(LoadNotice::ResetToDefaults { corrupt, reason });
                AppConfig::default()
            }
        };
        Ok(Loaded { value, notices })
    }

    /// Saves `config.toml` atomically, rotating backups. Does nothing if the content is
    /// unchanged.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Io`] or [`ConfigError::Serialise`].
    pub fn save_config(&self, config: &AppConfig) -> Result<(), ConfigError> {
        self.write_document(&self.config_path(), CONFIG_PREFIX, config)
    }

    // -----------------------------------------------------------------------------------------
    // Profiles
    // -----------------------------------------------------------------------------------------

    /// Loads every profile, sorted by name (case-insensitive), with the same recovery rules
    /// as [`ConfigStore::load_config`]. Unrecoverable profiles are left out with a
    /// [`LoadNotice::ProfileDropped`].
    ///
    /// # Errors
    ///
    /// [`ConfigError::Io`] when the file system fails.
    pub fn load_profiles(&self) -> Result<Loaded<Vec<Profile>>, ConfigError> {
        let mut notices = Vec::new();
        let mut loaded: Vec<(PathBuf, String, Profile)> = Vec::new();
        for path in self.profile_files()? {
            let stem = file_stem(&path);
            let prefix = profile_prefix(&stem);
            match self.load_document::<Profile>(&path, &prefix, &mut notices)? {
                Outcome::Absent => {}
                Outcome::Unrecoverable { corrupt, reason } => {
                    tracing::warn!(?corrupt, "profile unreadable, skipped");
                    notices.push(LoadNotice::ProfileDropped { corrupt, reason });
                }
                Outcome::Loaded(mut profile) => {
                    if validate_profile_name(&profile.name).is_err() {
                        profile.name = stem.clone();
                    }
                    loaded.push((path, stem, profile));
                }
            }
        }

        // Files already stored under their profile's stem claim it first, so a
        // copy such as `race - Copy.toml` never overwrites `race.toml`.
        loaded.sort_by_key(|(_, stem, profile)| {
            let canonical = profile_file_stem(&profile.name);
            if *stem == canonical {
                0
            } else if stem.eq_ignore_ascii_case(&canonical) {
                1
            } else {
                2
            }
        });
        let mut taken: Vec<String> = Vec::new();
        let mut profiles: Vec<Profile> = Vec::with_capacity(loaded.len());
        for (path, stem, mut profile) in loaded {
            if taken.contains(&profile_file_stem(&profile.name)) {
                profile.name = unique_name(&profile.name, &taken);
            }
            // Keep the file name in step with the profile name.
            let canonical = profile_file_stem(&profile.name);
            if canonical != stem {
                let target = self.profile_path(&profile.name);
                if stem.eq_ignore_ascii_case(&canonical) {
                    // Only the case differs. On a case-insensitive file system
                    // the target is this same file, so rename it: writing the
                    // target and deleting the source would delete the profile.
                    fs::rename(&path, &target).map_err(|e| ConfigError::io(&path, e))?;
                } else {
                    self.write_document(&target, &profile_prefix(&canonical), &profile)?;
                    remove_file_if_exists(&path)?;
                }
            }
            taken.push(canonical);
            profiles.push(profile);
        }
        profiles.sort_by_key(|p| p.name.to_lowercase());
        Ok(Loaded {
            value: profiles,
            notices,
        })
    }

    /// Loads every profile; if there are none, saves and returns the three presets for
    /// `monitor` (EDIT-09).
    ///
    /// # Errors
    ///
    /// [`ConfigError::Io`] or [`ConfigError::Serialise`].
    pub fn ensure_profiles(
        &self,
        monitor: &MonitorKey,
    ) -> Result<Loaded<Vec<Profile>>, ConfigError> {
        let mut loaded = self.load_profiles()?;
        if loaded.value.is_empty() {
            for preset in Profile::presets(monitor) {
                self.save_profile(&preset)?;
                loaded.value.push(preset);
            }
        }
        Ok(loaded)
    }

    /// Loads one profile by name.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ProfileNotFound`] if it does not exist or cannot be recovered.
    pub fn load_profile(&self, name: &str) -> Result<Loaded<Profile>, ConfigError> {
        let path = self.profile_path(name);
        let prefix = profile_prefix(&profile_file_stem(name));
        let mut notices = Vec::new();
        match self.load_document::<Profile>(&path, &prefix, &mut notices)? {
            Outcome::Loaded(value) => Ok(Loaded { value, notices }),
            Outcome::Absent | Outcome::Unrecoverable { .. } => {
                Err(ConfigError::ProfileNotFound(name.to_owned()))
            }
        }
    }

    /// Saves a profile (creating or overwriting its file) atomically with backups.
    ///
    /// # Errors
    ///
    /// [`ConfigError::InvalidProfileName`], [`ConfigError::Io`] or
    /// [`ConfigError::Serialise`].
    pub fn save_profile(&self, profile: &Profile) -> Result<(), ConfigError> {
        let name = validate_profile_name(&profile.name)?;
        let prefix = profile_prefix(&profile_file_stem(&name));
        self.write_document(&self.profile_path(&name), &prefix, profile)
    }

    /// Saves a new profile.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ProfileExists`] if the name (or its file stem) is taken.
    pub fn create_profile(&self, profile: &Profile) -> Result<(), ConfigError> {
        let name = validate_profile_name(&profile.name)?;
        if self.profile_path(&name).exists() {
            return Err(ConfigError::ProfileExists(name));
        }
        self.save_profile(profile)
    }

    /// Copies `source` to a new profile named `new_name` and returns it.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ProfileNotFound`] or [`ConfigError::ProfileExists`].
    pub fn clone_profile(&self, source: &str, new_name: &str) -> Result<Profile, ConfigError> {
        let mut profile = self.load_profile(source)?.value;
        profile.name = validate_profile_name(new_name)?;
        self.create_profile(&profile)?;
        Ok(profile)
    }

    /// Renames a profile, and updates the active profile and auto-switch rules in
    /// `config.toml` that referred to it.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ProfileNotFound`], [`ConfigError::ProfileExists`] or
    /// [`ConfigError::InvalidProfileName`].
    pub fn rename_profile(&self, old: &str, new: &str) -> Result<(), ConfigError> {
        let new = validate_profile_name(new)?;
        let mut profile = self.load_profile(old)?.value;
        let old_path = self.profile_path(old);
        let new_path = self.profile_path(&new);
        let same_file = old_path == new_path;
        if !same_file && new_path.exists() {
            return Err(ConfigError::ProfileExists(new));
        }
        let old_name = std::mem::replace(&mut profile.name, new.clone());
        self.save_profile(&profile)?;
        if !same_file {
            remove_file_if_exists(&old_path)?;
        }
        self.update_config(|config| {
            if config.active_profile.eq_ignore_ascii_case(&old_name) {
                config.active_profile = new.clone();
            }
            for rule in &mut config.auto_switch {
                if rule.profile.eq_ignore_ascii_case(&old_name) {
                    rule.profile = new.clone();
                }
            }
        })
    }

    /// Deletes a profile. Its last content is kept as
    /// `backups/profile-<stem>-deleted.toml`. If it was active, the first remaining profile
    /// becomes active; auto-switch rules pointing at it are removed.
    ///
    /// # Errors
    ///
    /// [`ConfigError::LastProfile`] when it is the only profile,
    /// [`ConfigError::ProfileNotFound`] when it does not exist.
    pub fn delete_profile(&self, name: &str) -> Result<(), ConfigError> {
        let path = self.profile_path(name);
        if !path.exists() {
            return Err(ConfigError::ProfileNotFound(name.to_owned()));
        }
        let remaining: Vec<PathBuf> = self
            .profile_files()?
            .into_iter()
            .filter(|p| *p != path)
            .collect();
        if remaining.is_empty() {
            return Err(ConfigError::LastProfile);
        }
        let deleted_copy = self.backups_dir().join(format!(
            "{}-deleted.toml",
            profile_prefix(&profile_file_stem(name))
        ));
        fs::rename(&path, &deleted_copy).map_err(|e| ConfigError::io(&path, e))?;
        let next_active = self
            .load_profiles()?
            .value
            .into_iter()
            .next()
            .map(|p| p.name);
        self.update_config(|config| {
            if config.active_profile.eq_ignore_ascii_case(name)
                && let Some(next) = &next_active
            {
                config.active_profile = next.clone();
            }
            config
                .auto_switch
                .retain(|rule| !rule.profile.eq_ignore_ascii_case(name));
        })
    }

    /// Writes the profile `name` to `destination` as a standalone `.toml` (PLAT-20).
    ///
    /// # Errors
    ///
    /// [`ConfigError::ProfileNotFound`] or [`ConfigError::Io`].
    pub fn export_profile(&self, name: &str, destination: &Path) -> Result<(), ConfigError> {
        let profile = self.load_profile(name)?.value;
        write_atomic(destination, &profile_to_toml(&profile)?)
    }

    /// Imports a profile `.toml`. If its name is taken it becomes `Name (2)`, `Name (3)`...
    /// Returns the saved profile.
    ///
    /// # Errors
    ///
    /// [`ConfigError::TooLarge`], [`ConfigError::Malformed`] or [`ConfigError::Io`].
    pub fn import_profile(&self, source: &Path) -> Result<Profile, ConfigError> {
        let text = read_import(source)?;
        let mut profile = profile_from_toml(&text)?;
        if validate_profile_name(&profile.name).is_err() {
            profile.name = file_stem(source);
        }
        self.save_imported(profile)
    }

    /// Writes the profile `name` with its DDUs and theme to `destination` as a
    /// `.slip.toml` layout (EDIT-10). `global_theme` is used when the profile has no
    /// override.
    ///
    /// # Errors
    ///
    /// [`ConfigError::ProfileNotFound`] or [`ConfigError::Io`].
    pub fn export_layout(
        &self,
        name: &str,
        global_theme: &Theme,
        destination: &Path,
    ) -> Result<(), ConfigError> {
        let profile = self.load_profile(name)?.value;
        let text = SharedLayout::from_profile(&profile, global_theme).to_toml_string()?;
        write_atomic(destination, &text)
    }

    /// Imports a `.slip.toml` layout as a new profile whose theme override is the layout's
    /// theme. Widgets keep their saved monitors; call [`crate::recover_layout`] to move them
    /// onto this machine's monitors. Returns the saved profile.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NotALayout`], [`ConfigError::TooLarge`], [`ConfigError::Malformed`]
    /// or [`ConfigError::Io`].
    pub fn import_layout(&self, source: &Path) -> Result<Profile, ConfigError> {
        let text = read_import(source)?;
        let mut profile = SharedLayout::from_toml_str(&text)?.into_profile();
        if validate_profile_name(&profile.name).is_err() {
            profile.name = file_stem(source);
        }
        self.save_imported(profile)
    }

    // -----------------------------------------------------------------------------------------
    // Internals
    // -----------------------------------------------------------------------------------------

    fn save_imported(&self, mut profile: Profile) -> Result<Profile, ConfigError> {
        let taken: Vec<String> = self.profile_files()?.iter().map(|p| file_stem(p)).collect();
        profile.name = unique_name(&validate_profile_name(&profile.name)?, &taken);
        self.create_profile(&profile)?;
        Ok(profile)
    }

    fn update_config(&self, change: impl FnOnce(&mut AppConfig)) -> Result<(), ConfigError> {
        let mut config = self.load_config()?.value;
        change(&mut config);
        self.save_config(&config)
    }

    fn profile_files(&self) -> Result<Vec<PathBuf>, ConfigError> {
        let dir = self.profiles_dir();
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ConfigError::io(&dir, e)),
        };
        let mut files = Vec::new();
        for entry in entries {
            let path = entry.map_err(|e| ConfigError::io(&dir, e))?.path();
            if path.is_file() && path.extension().is_some_and(|ext| ext == "toml") {
                files.push(path);
            }
        }
        files.sort();
        Ok(files)
    }

    fn load_document<T: Document>(
        &self,
        path: &Path,
        prefix: &str,
        notices: &mut Vec<LoadNotice>,
    ) -> Result<Outcome<T>, ConfigError> {
        let Some(text) = read_text(path)? else {
            return Ok(Outcome::Absent);
        };
        let reason = match text.and_then(|text| T::decode(&text)) {
            Ok((value, from)) => {
                if from < CURRENT_SCHEMA_VERSION {
                    tracing::info!(?path, from, "migrated configuration file");
                    self.write_document(path, prefix, &value)?;
                    notices.push(LoadNotice::Migrated {
                        path: path.to_owned(),
                        from,
                        to: CURRENT_SCHEMA_VERSION,
                    });
                }
                return Ok(Outcome::Loaded(value));
            }
            Err(reason) => reason,
        };
        // Corrupt: keep the bad file for diagnosis, then restore the newest good backup.
        let corrupt = self.backups_dir().join(format!("{prefix}-corrupt.toml"));
        fs::rename(path, &corrupt).map_err(|e| ConfigError::io(path, e))?;
        for n in 1..=MAX_BACKUPS {
            let backup = self.backup_path(prefix, n);
            let Some(Ok(text)) = read_text(&backup)? else {
                continue;
            };
            if let Ok((value, _)) = T::decode(&text) {
                tracing::warn!(?path, ?backup, "restored configuration from backup");
                // The corrupt file was moved away, so this write does not rotate backups.
                write_atomic(path, &value.encode()?)?;
                notices.push(LoadNotice::RecoveredFromBackup {
                    path: backup,
                    corrupt,
                    reason,
                });
                return Ok(Outcome::Loaded(value));
            }
        }
        Ok(Outcome::Unrecoverable { corrupt, reason })
    }

    fn write_document<T: Document>(
        &self,
        path: &Path,
        prefix: &str,
        value: &T,
    ) -> Result<(), ConfigError> {
        let text = value.encode()?;
        if fs::read_to_string(path).is_ok_and(|existing| existing == text) {
            return Ok(());
        }
        self.rotate_backups(path, prefix)?;
        write_atomic(path, &text)
    }

    /// Shifts `prefix-1..4` to `prefix-2..5` (dropping the oldest) and copies the current
    /// file to `prefix-1`.
    fn rotate_backups(&self, current: &Path, prefix: &str) -> Result<(), ConfigError> {
        if !current.is_file() {
            return Ok(());
        }
        let dir = self.backups_dir();
        fs::create_dir_all(&dir).map_err(|e| ConfigError::io(&dir, e))?;
        remove_file_if_exists(&self.backup_path(prefix, MAX_BACKUPS))?;
        for n in (1..MAX_BACKUPS).rev() {
            let from = self.backup_path(prefix, n);
            if from.is_file() {
                let to = self.backup_path(prefix, n + 1);
                fs::rename(&from, &to).map_err(|e| ConfigError::io(&from, e))?;
            }
        }
        let first = self.backup_path(prefix, 1);
        fs::copy(current, &first).map_err(|e| ConfigError::io(&first, e))?;
        Ok(())
    }
}

fn profile_prefix(stem: &str) -> String {
    format!("profile-{stem}")
}

fn file_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.strip_suffix(".slip.toml")
        .or_else(|| name.strip_suffix(".toml"))
        .unwrap_or(&name)
        .to_owned()
}

/// `base`, or `base (2)`, `base (3)`... whose file stem is not in `taken_stems`.
fn unique_name(base: &str, taken_stems: &[String]) -> String {
    let free = |name: &str| !taken_stems.contains(&profile_file_stem(name));
    if free(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n: u64| format!("{base} ({n})"))
        .find(|name| free(name))
        .unwrap_or_else(|| base.to_owned())
}

/// Reads a file. `Ok(None)` if it does not exist; `Ok(Some(Err))` if its content cannot be
/// used (too large, not UTF-8), which callers treat as corruption.
fn read_text(path: &Path) -> Result<Option<Result<String, String>>, ConfigError> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ConfigError::io(path, e)),
    };
    if metadata.len() > MAX_FILE_SIZE {
        return Ok(Some(Err(format!(
            "file is {} bytes, over the {MAX_FILE_SIZE} byte limit",
            metadata.len()
        ))));
    }
    match fs::read(path) {
        Ok(bytes) => Ok(Some(
            String::from_utf8(bytes).map_err(|_| "file is not valid UTF-8".to_owned()),
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ConfigError::io(path, e)),
    }
}

/// Reads a user-chosen import file, enforcing the size limit.
fn read_import(path: &Path) -> Result<String, ConfigError> {
    match read_text(path)? {
        None => Err(ConfigError::io(
            path,
            std::io::Error::from(ErrorKind::NotFound),
        )),
        Some(Ok(text)) => Ok(text),
        Some(Err(reason)) => {
            let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if size > MAX_FILE_SIZE {
                Err(ConfigError::TooLarge {
                    path: path.to_owned(),
                    size,
                    max: MAX_FILE_SIZE,
                })
            } else {
                Err(ConfigError::Malformed(reason))
            }
        }
    }
}

/// Writes `text` to a temporary file next to `path`, flushes it to disk and renames it over
/// `path`, so a crash never leaves a half-written file.
fn write_atomic(path: &Path, text: &str) -> Result<(), ConfigError> {
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    let result = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if let Err(e) = result {
        // Best effort: the temporary file is garbage either way.
        let _ = fs::remove_file(&tmp);
        return Err(ConfigError::io(path, e));
    }
    Ok(())
}

fn remove_file_if_exists(path: &Path) -> Result<(), ConfigError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(ConfigError::io(path, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(profile_file_stem("Sprint Race"), "sprint-race");
        assert_eq!(profile_file_stem("GT3/Endurance"), "gt3_endurance");
        assert_eq!(profile_file_stem("Clasificación"), "clasificaci_n");
        assert_eq!(profile_file_stem("CON"), "_con");
        assert_eq!(profile_file_stem("com1"), "_com1");
        assert_eq!(profile_file_stem("   "), "profile");
        assert_eq!(profile_file_stem(&"x".repeat(200)).len(), 64);
    }

    #[test]
    fn names_are_validated() {
        assert!(validate_profile_name("").is_err());
        assert!(validate_profile_name("a\nb").is_err());
        assert!(validate_profile_name(&"x".repeat(65)).is_err());
        assert_eq!(validate_profile_name("  Sprint ").unwrap(), "Sprint");
    }

    #[test]
    fn unique_name_appends_counter() {
        let taken = vec!["sprint".to_owned(), "sprint-_2_".to_owned()];
        assert_eq!(unique_name("Sprint", &taken), "Sprint (3)");
        assert_eq!(unique_name("Other", &taken), "Other");
    }
}
