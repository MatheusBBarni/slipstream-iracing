//! Updates (PKG-02, PKG-03) and release notes (PKG-09).
//!
//! Slipstream is installed and updated by Velopack. [`run_installer_hooks`]
//! runs first in `main` and handles install and uninstall hooks. Once `main`
//! holds the single-instance lock, [`apply_pending_update`] installs an update
//! downloaded in an earlier run, so updates install on the next launch and
//! never during a session (PKG-02).
//!
//! The update check is the one network request made by default, and it is
//! opt-out (NFR-21). It reads the GitHub releases of the repository baked in
//! at build time through `SLIPSTREAM_UPDATE_REPO`. A build without it (any
//! developer build) never checks. The check sends nothing about the user:
//! it is a plain request for the release list.

use slipstream_config::UpdateChannel;

/// Releases repository, set by the release workflow.
const REPO: Option<&str> = option_env!("SLIPSTREAM_UPDATE_REPO");

/// The version of this build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Release notes of every version, newest first (generated from
/// conventional commits by git-cliff at release time).
const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// Where the update check stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateState {
    /// Not checked yet this run.
    #[default]
    Idle,
    /// Turned off in Settings.
    Off,
    /// A developer build: no releases repository is compiled in.
    NotConfigured,
    /// Not installed through the installer (e.g. run from `cargo run`).
    NotInstalled,
    /// Waiting for the session to end before checking (PKG-02).
    WaitingForSession,
    Checking,
    UpToDate,
    /// Downloaded; installs the next time Slipstream starts.
    Ready(String),
    Failed(String),
}

impl UpdateState {
    /// One line for the settings window.
    pub fn label(&self) -> String {
        match self {
            Self::Idle => "Not checked yet".to_owned(),
            Self::Off => "Update checks are off".to_owned(),
            Self::NotConfigured => "This build has no update feed (developer build)".to_owned(),
            Self::NotInstalled => {
                "This copy did not come from the installer, so it cannot update itself".to_owned()
            }
            Self::WaitingForSession => "Checks after the current session ends".to_owned(),
            Self::Checking => "Checking for updates…".to_owned(),
            Self::UpToDate => format!("Slipstream {VERSION} is up to date"),
            Self::Ready(version) => {
                format!(
                    "Version {version} is downloaded and installs the next time Slipstream starts"
                )
            }
            Self::Failed(error) => format!("The update check failed: {error}"),
        }
    }

    /// Whether a check can start from this state.
    pub fn can_check(&self) -> bool {
        !matches!(self, Self::Checking | Self::Ready(_) | Self::NotConfigured)
    }
}

/// Velopack's start-up hook. Must run before anything else in `main`: during
/// install, update and uninstall it may exit the process. It does not apply a
/// downloaded update, because another instance may be running; see
/// [`apply_pending_update`]. Returns true when Velopack just restarted the
/// app after applying an update.
pub fn run_installer_hooks() -> bool {
    // Velopack clears this variable in `run`, so read it first.
    let restarted = std::env::var_os("VELOPACK_RESTART").is_some();
    velopack::VelopackApp::build()
        .set_auto_apply_on_startup(false)
        .run();
    restarted
}

/// Applies an update downloaded in an earlier run, then restarts the app
/// (PKG-02). Call only while holding the single-instance lock, so a second
/// launch never replaces the install under a running instance. Does nothing
/// when no update is waiting or the app is not installed.
pub fn apply_pending_update() {
    let Ok(manager) = velopack::UpdateManager::new(velopack::sources::NoneSource {}, None, None)
    else {
        return;
    };
    if let Some(pending) = manager.get_update_pending_restart() {
        tracing::info!(version = %pending.Version, "installing the downloaded update");
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        if let Err(error) = manager.apply_updates_and_restart_with_args(&pending, &args) {
            tracing::warn!(%error, "could not install the downloaded update");
        }
    }
}

/// Whether this build can check at all.
pub fn configured() -> bool {
    REPO.is_some()
}

/// Checks the channel's feed and downloads a newer release. Blocking: run it
/// on a background thread. Never applies the update (PKG-02).
pub fn check_and_download(channel: UpdateChannel) -> UpdateState {
    let Some(repo) = REPO else {
        return UpdateState::NotConfigured;
    };
    let source = velopack::sources::GithubSource::new(repo, None, channel == UpdateChannel::Beta);
    let options = velopack::UpdateOptions {
        // Releases are packed with `--channel stable` or `--channel beta`
        // (PKG-03). Downgrades stay off: Velopack only installs packages
        // newer than the running one, so an older Stable build would be
        // downloaded and discarded at every start. After switching from Beta
        // back to Stable, the next newer Stable release is picked up.
        ExplicitChannel: Some(channel.as_str().to_owned()),
        AllowVersionDowngrade: false,
        MaximumDeltasBeforeFallback: 0,
    };
    let manager = match velopack::UpdateManager::new(source, Some(options), None) {
        Ok(manager) => manager,
        Err(velopack::Error::NotInstalled(_)) => return UpdateState::NotInstalled,
        Err(error) => return UpdateState::Failed(error.to_string()),
    };
    if let Some(pending) = manager.get_update_pending_restart() {
        return UpdateState::Ready(pending.Version);
    }
    match manager.check_for_updates() {
        Ok(velopack::UpdateCheck::UpdateAvailable(info)) => {
            let version = info.TargetFullRelease.Version.clone();
            match manager.download_updates(&info, None) {
                Ok(()) => UpdateState::Ready(version),
                Err(error) => UpdateState::Failed(error.to_string()),
            }
        }
        Ok(_) => UpdateState::UpToDate,
        Err(error) => UpdateState::Failed(error.to_string()),
    }
}

/// The release notes for `version` from the changelog: the text under its
/// `## [version]` heading, up to the next version.
pub fn release_notes(version: &str) -> Option<String> {
    notes_in(CHANGELOG, version)
}

fn notes_in(changelog: &str, version: &str) -> Option<String> {
    let heading = format!("## [{version}]");
    let start = changelog.find(&heading)?;
    let body = &changelog[start..];
    let body = body.split_once('\n').map_or("", |(_, rest)| rest);
    let end = body.find("\n## ").map_or(body.len(), |ix| ix + 1);
    let notes = body[..end].trim();
    (!notes.is_empty()).then(|| notes.to_owned())
}

/// What to tell the user about this version at start: `Some(notice)` the
/// first time a new version runs after an update. A fresh install (no
/// version seen yet) shows nothing.
pub fn after_update_notice(last_seen: Option<&str>) -> Option<String> {
    let last = last_seen?;
    (last != VERSION).then(|| {
        format!("Slipstream was updated to {VERSION}. Settings > Advanced shows what's new.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "# Changelog\n\n## [0.2.0] - 2027-01-10\n\n### Features\n\n- Stream canvas\n\n## [0.1.0] - 2026-12-01\n\n- First release\n";

    #[test]
    fn notes_are_the_section_of_one_version() {
        assert_eq!(
            notes_in(LOG, "0.2.0").as_deref(),
            Some("### Features\n\n- Stream canvas")
        );
        assert_eq!(notes_in(LOG, "0.1.0").as_deref(), Some("- First release"));
        assert_eq!(notes_in(LOG, "9.9.9"), None);
    }

    #[test]
    fn the_shipped_changelog_has_this_version() {
        assert!(
            release_notes(VERSION).is_some(),
            "CHANGELOG.md needs a ## [{VERSION}] section"
        );
    }

    #[test]
    fn notice_only_after_an_update() {
        assert_eq!(after_update_notice(None), None);
        assert_eq!(after_update_notice(Some(VERSION)), None);
        assert!(after_update_notice(Some("0.0.1")).is_some());
    }

    #[test]
    fn developer_builds_never_check() {
        if !configured() {
            assert_eq!(
                check_and_download(UpdateChannel::Stable),
                UpdateState::NotConfigured
            );
        }
    }
}
