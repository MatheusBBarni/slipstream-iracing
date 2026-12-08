//! The telemetry thread (PRD "Threading rules").
//!
//! One dedicated OS thread owns the SDK connection and a current-thread
//! tokio runtime; nothing else touches the memory map. After each frame it
//! runs the derivation engine and publishes `Arc<RaceSnapshot>` into a
//! `tokio::sync::watch` latest-value channel: slow consumers skip frames,
//! they never queue them. The GPUI thread awaits `changed()` on its own
//! executor (watch channels need no runtime to be awaited).
//!
//! Lifecycle: in `Live` mode the thread polls for iRacing once a second
//! (PLAT-01, NFR-07) and reconnects after a sim restart without user action.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use slipstream_model::snapshot::Connection;
use slipstream_model::track_map::TrackPath;
use slipstream_model::{DerivationEngine, EngineSettings, RaceSnapshot};
use tokio::sync::{mpsc, watch};

use crate::mock::MockSource;
use crate::source::{
    ReplayCommand, ReplayPosition, SourceEvent, SourceKind, SourceRequest, TelemetryError,
    TelemetrySource,
};

/// How often to look for iRacing while waiting (NFR-07).
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Seed of the mock simulator used for preview data.
pub const MOCK_SEED: u64 = 7;
const STATUS_INTERVAL: Duration = Duration::from_millis(250);

/// Commands from the app to the telemetry thread.
#[derive(Debug, Clone)]
pub enum ServiceCommand {
    SetSource(SourceRequest),
    Replay(ReplayCommand),
    Settings(EngineSettings),
    Shutdown,
}

/// Connection status for the tray and Settings (PLAT-04).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServiceStatus {
    pub connection: Connection,
    pub source: Option<SourceKind>,
    pub replay: Option<ReplayPosition>,
    /// Last error, for the Settings status line (never contains driver names).
    pub message: Option<String>,
}

/// Options for [`TelemetryService::spawn`].
#[derive(Debug, Clone)]
pub struct ServiceOptions {
    pub source: SourceRequest,
    pub engine: EngineSettings,
    /// Where recorded track paths are cached (one TOML file per track id).
    pub track_cache_dir: Option<PathBuf>,
}

impl Default for ServiceOptions {
    fn default() -> Self {
        Self {
            source: SourceRequest::Live,
            engine: EngineSettings::default(),
            track_cache_dir: None,
        }
    }
}

/// Handle to the telemetry thread. Dropping it stops the thread.
#[derive(Debug)]
pub struct TelemetryService {
    commands: mpsc::UnboundedSender<ServiceCommand>,
    snapshots: watch::Receiver<Arc<RaceSnapshot>>,
    status: watch::Receiver<ServiceStatus>,
    thread: Option<JoinHandle<()>>,
}

impl TelemetryService {
    pub fn spawn(options: ServiceOptions) -> std::io::Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (snap_tx, snap_rx) = watch::channel(Arc::new(RaceSnapshot::default()));
        let (status_tx, status_rx) = watch::channel(ServiceStatus::default());
        let thread = std::thread::Builder::new()
            .name("slipstream-telemetry".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::error!("telemetry runtime failed to start: {e}");
                        return;
                    }
                };
                runtime.block_on(run(options, cmd_rx, snap_tx, status_tx));
            })?;
        Ok(Self {
            commands: cmd_tx,
            snapshots: snap_rx,
            status: status_rx,
            thread: Some(thread),
        })
    }

    /// A new receiver of the latest snapshot.
    pub fn snapshots(&self) -> watch::Receiver<Arc<RaceSnapshot>> {
        self.snapshots.clone()
    }

    pub fn status(&self) -> watch::Receiver<ServiceStatus> {
        self.status.clone()
    }

    pub fn send(&self, command: ServiceCommand) {
        // The thread only stops on Shutdown or drop; a failed send means it
        // already exited, which the status channel reports.
        let _ = self.commands.send(command);
    }
}

impl Drop for TelemetryService {
    fn drop(&mut self) {
        let _ = self.commands.send(ServiceCommand::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn connection_for(kind: SourceKind) -> Connection {
    match kind {
        SourceKind::Live => Connection::Live,
        SourceKind::Replay => Connection::Replay,
        SourceKind::Mock => Connection::Preview,
    }
}

async fn open(request: &SourceRequest) -> Result<Box<dyn TelemetrySource>, TelemetryError> {
    Ok(match request {
        SourceRequest::Live => Box::new(crate::live::connect().await?),
        SourceRequest::Replay(path) => Box::new(crate::replay::open(path)?),
        SourceRequest::Mock => Box::new(MockSource::new(MOCK_SEED)),
    })
}

fn path_file(dir: &Path, track_id: i32) -> PathBuf {
    dir.join(format!("track-{track_id}.toml"))
}

fn load_track_paths(dir: &Path, engine: &mut DerivationEngine) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "toml")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            match toml::from_str::<TrackPath>(&text) {
                Ok(track) => engine.add_track_path(track),
                Err(e) => tracing::warn!("ignoring unreadable track path {}: {e}", path.display()),
            }
        }
    }
}

fn save_track_path(dir: &Path, track: &TrackPath) {
    let result = std::fs::create_dir_all(dir).and_then(|()| {
        let text = toml::to_string(track).map_err(std::io::Error::other)?;
        std::fs::write(path_file(dir, track.track_id), text)
    });
    if let Err(e) = result {
        tracing::warn!(
            "could not cache track path for track {}: {e}",
            track.track_id
        );
    }
}

enum Step {
    Command(Option<ServiceCommand>),
    Event(Result<Option<SourceEvent>, TelemetryError>),
}

async fn run(
    options: ServiceOptions,
    mut commands: mpsc::UnboundedReceiver<ServiceCommand>,
    snapshots: watch::Sender<Arc<RaceSnapshot>>,
    status: watch::Sender<ServiceStatus>,
) {
    let mut engine = DerivationEngine::new(options.engine);
    if let Some(dir) = &options.track_cache_dir {
        load_track_paths(dir, &mut engine);
    }
    let mut request = options.source;

    loop {
        let source = open(&request).await;
        let mut source = match source {
            Ok(source) => source,
            Err(error) => {
                let waiting = Arc::new(RaceSnapshot::default());
                if snapshots.borrow().connection != Connection::Waiting {
                    snapshots.send_replace(waiting);
                }
                let message = match (&request, &error) {
                    (SourceRequest::Live, TelemetryError::Unavailable(_)) => None,
                    _ => Some(error.to_string()),
                };
                status.send_if_modified(|s| {
                    let next = ServiceStatus {
                        connection: Connection::Waiting,
                        source: None,
                        replay: None,
                        message: message.clone(),
                    };
                    let changed = *s != next;
                    *s = next;
                    changed
                });
                // Wait for a command or the next poll.
                let command = tokio::select! {
                    command = commands.recv() => Some(command),
                    () = tokio::time::sleep(POLL_INTERVAL) => None,
                };
                match command {
                    Some(Some(ServiceCommand::SetSource(next))) => request = next,
                    Some(Some(ServiceCommand::Settings(s))) => engine.set_settings(s),
                    Some(Some(ServiceCommand::Replay(_))) | None => {}
                    Some(Some(ServiceCommand::Shutdown) | None) => return,
                }
                continue;
            }
        };

        let kind = source.kind();
        let connection = connection_for(kind);
        tracing::info!("telemetry source opened: {kind:?}");
        engine.reset_history();
        status.send_replace(ServiceStatus {
            connection,
            source: Some(kind),
            replay: source.position(),
            message: None,
        });
        let mut last_status = tokio::time::Instant::now();

        loop {
            let step = tokio::select! {
                command = commands.recv() => Step::Command(command),
                event = source.next_event() => Step::Event(event),
            };
            match step {
                Step::Command(None | Some(ServiceCommand::Shutdown)) => return,
                Step::Command(Some(ServiceCommand::SetSource(next))) => {
                    request = next;
                    break;
                }
                Step::Command(Some(ServiceCommand::Settings(s))) => engine.set_settings(s),
                Step::Command(Some(ServiceCommand::Replay(command))) => {
                    if let Err(e) = source.control(command) {
                        tracing::debug!("replay command ignored: {e}");
                    }
                    status.send_modify(|s| s.replay = source.position());
                }
                Step::Event(Ok(Some(SourceEvent::Session(update)))) => {
                    engine.set_session(update.info, Some(update.raw));
                }
                Step::Event(Ok(Some(SourceEvent::Frame(frame)))) => {
                    let mut snapshot = engine.process(&frame, connection);
                    snapshot.local_clock = Some(local_clock());
                    snapshots.send_replace(Arc::new(snapshot));
                    if let Some(track) = engine.take_recorded_path()
                        && let Some(dir) = &options.track_cache_dir
                    {
                        save_track_path(dir, &track);
                    }
                    if kind == SourceKind::Replay && last_status.elapsed() >= STATUS_INTERVAL {
                        last_status = tokio::time::Instant::now();
                        status.send_modify(|s| s.replay = source.position());
                    }
                }
                Step::Event(Ok(Some(SourceEvent::Discontinuity))) => engine.reset_history(),
                Step::Event(Ok(Some(SourceEvent::EndOfReplay))) => {
                    status.send_modify(|s| s.replay = source.position());
                }
                Step::Event(Ok(None)) => {
                    tracing::info!("telemetry source ended: {kind:?}");
                    break;
                }
                Step::Event(Err(e)) => {
                    tracing::warn!("telemetry source lost: {e}");
                    status.send_modify(|s| s.message = Some(e.to_string()));
                    break;
                }
            }
        }
    }
}

/// Seconds since local midnight on this PC (the standings clock, W3).
fn local_clock() -> u32 {
    let now = jiff::ZonedDateTime::now();
    let seconds =
        i32::from(now.hour()) * 3600 + i32::from(now.minute()) * 60 + i32::from(now.second());
    u32::try_from(seconds).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn wait_for(
        rx: &mut watch::Receiver<Arc<RaceSnapshot>>,
        timeout: Duration,
        pred: impl Fn(&RaceSnapshot) -> bool,
    ) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if pred(&rx.borrow_and_update()) {
                return true;
            }
            match tokio::time::timeout_at(deadline, rx.changed()).await {
                Ok(Ok(())) => {}
                _ => return false,
            }
        }
    }

    #[tokio::test]
    async fn mock_publishes_snapshots_then_switches_to_waiting() {
        let service = TelemetryService::spawn(ServiceOptions {
            source: SourceRequest::Mock,
            ..ServiceOptions::default()
        })
        .unwrap();
        let mut rx = service.snapshots();
        assert!(
            wait_for(&mut rx, Duration::from_secs(5), |s| s.connection
                == Connection::Preview
                && !s.standings.rows.is_empty())
            .await
        );
        // No iRacing on a CI machine: Live falls back to waiting.
        service.send(ServiceCommand::SetSource(SourceRequest::Live));
        let live_or_waiting = wait_for(&mut rx, Duration::from_secs(5), |s| {
            matches!(s.connection, Connection::Waiting | Connection::Live)
        })
        .await;
        assert!(live_or_waiting);
        drop(service);
    }

    #[test]
    fn track_paths_round_trip_through_the_cache() {
        let dir =
            std::env::temp_dir().join(format!("slipstream-track-cache-{}", std::process::id()));
        let track = TrackPath {
            track_id: 42,
            points: vec![[0.0, 0.0], [1.0, 0.5]],
            aspect: 2.0,
        };
        save_track_path(&dir, &track);
        let text = std::fs::read_to_string(path_file(&dir, 42)).unwrap();
        let back: TrackPath = toml::from_str(&text).unwrap();
        assert_eq!(back, track);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
