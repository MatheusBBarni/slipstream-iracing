//! Error type.

use std::path::PathBuf;

use crate::migrate::MigrationError;

/// A configuration error.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// A file-system operation failed.
    #[error("I/O error on {path}: {source}")]
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The cause.
        #[source]
        source: std::io::Error,
    },
    /// A file is larger than [`crate::MAX_FILE_SIZE`].
    #[error("{path} is {size} bytes, over the {max} byte limit")]
    TooLarge {
        /// The file.
        path: PathBuf,
        /// Its size.
        size: u64,
        /// The limit.
        max: u64,
    },
    /// Imported text could not be parsed, migrated or deserialised. (Corrupt files in the
    /// store are recovered from backups instead and reported as a `LoadNotice`.)
    #[error("not a valid Slipstream file: {0}")]
    Malformed(String),
    /// Serialising to TOML failed.
    #[error("could not serialise configuration: {0}")]
    Serialise(#[from] toml::ser::Error),
    /// A migration failed.
    #[error(transparent)]
    Migration(#[from] MigrationError),
    /// No profile has this name.
    #[error("profile '{0}' not found")]
    ProfileNotFound(String),
    /// A profile with this name (or one that maps to the same file) already exists.
    #[error("a profile named '{0}' already exists")]
    ProfileExists(String),
    /// The name is empty, too long or contains control characters.
    #[error("invalid profile name '{name}': {reason}")]
    InvalidProfileName {
        /// The rejected name.
        name: String,
        /// Why.
        reason: &'static str,
    },
    /// The last remaining profile cannot be deleted.
    #[error("the last profile cannot be deleted")]
    LastProfile,
    /// The file is not a Slipstream layout (`.slip.toml`).
    #[error("not a Slipstream layout file")]
    NotALayout,
}

impl ConfigError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
