//! The `TelemetrySource` seam. Only adapters in this crate may talk to
//! pitwall or kerb; everything else sees this trait (CLAUDE.md architecture).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use slipstream_model::input::TelemetryFrame;
use slipstream_model::session::SessionInfo;

/// What kind of source produced the frames. Drives the PLAT-04 status line
/// and tray colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Live iRacing memory map (Windows only).
    Live,
    /// An `.ibt` file played back (any OS).
    Replay,
    /// Synthetic sample data for offline layout editing (EDIT-05) and the gallery.
    Mock,
}

/// A session YAML revision. `raw` is kept for the Telemetry Inspector (W15).
#[derive(Debug, Clone)]
pub struct SessionUpdate {
    pub info: Arc<SessionInfo>,
    pub raw: Arc<str>,
    /// `SessionInfoUpdate` counter from the SDK header.
    pub revision: i32,
}

/// Events a source yields, in order.
#[derive(Debug, Clone)]
pub enum SourceEvent {
    /// A new or changed session YAML. Always sent before the first frame.
    Session(SessionUpdate),
    /// One telemetry tick.
    Frame(Box<TelemetryFrame>),
    /// The replay position jumped (seek): the engine must drop all history.
    Discontinuity,
    /// Replay reached the end of the file (the source stays open and paused).
    EndOfReplay,
}

/// Playback commands for replay sources (PLAT-34).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplayCommand {
    Play,
    Pause,
    /// Seek to a fraction of the file, 0..=1.
    Seek(f64),
    /// Playback speed multiplier, clamped to 0.5..=8.
    Speed(f64),
}

/// Replay position, for the Settings replay controls.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ReplayPosition {
    pub current_s: f64,
    pub duration_s: f64,
    pub speed: f64,
    pub paused: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    /// The sim is not running (live) or the file is missing (replay).
    #[error("telemetry source not available: {0}")]
    Unavailable(String),
    #[error("live telemetry is only available on Windows")]
    UnsupportedPlatform,
    #[error("could not read telemetry: {0}")]
    Read(String),
    #[error("the source was lost: {0}")]
    Disconnected(String),
    #[error("this source does not support {0}")]
    Unsupported(&'static str),
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A producer of telemetry frames and session updates.
///
/// Implementations run on the telemetry thread inside its tokio runtime. They
/// must never write to the sim (NFR-20) and must never panic on malformed
/// data (NFR-12): a bad value becomes `None`/`NaN`, a lost connection becomes
/// `Err(TelemetryError::Disconnected)`.
pub trait TelemetrySource: Send {
    fn kind(&self) -> SourceKind;

    /// Waits for the next event. `Ok(None)` means the source ended cleanly
    /// (live: the sim closed); the service then falls back to waiting.
    fn next_event(&mut self) -> BoxFuture<'_, Result<Option<SourceEvent>, TelemetryError>>;

    /// Applies a replay command. Live sources return `Unsupported`.
    fn control(&mut self, command: ReplayCommand) -> Result<(), TelemetryError> {
        let _ = command;
        Err(TelemetryError::Unsupported("replay controls"))
    }

    /// Current replay position, if this is a replay.
    fn position(&self) -> Option<ReplayPosition> {
        None
    }
}

/// Which source the telemetry service should run.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceRequest {
    /// Wait for iRacing and connect automatically (PLAT-01).
    Live,
    /// Play an `.ibt` file.
    Replay(PathBuf),
    /// Run the deterministic mock simulator.
    Mock,
}
