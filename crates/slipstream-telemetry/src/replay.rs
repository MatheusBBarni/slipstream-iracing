//! `.ibt` replay adapter (any OS, PLAT-34).
//!
//! Rows come from pitwall's [`IbtReader`]. The variable layout and the raw
//! session YAML are read from the file header directly (see [`crate::ibt`]
//! for why). Pacing uses tokio time, so tests drive it with
//! `tokio::time::pause()`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use pitwall::IbtReader;
use tokio::time::Instant;

use crate::decode::{FrameDecoder, decode_sim_text, session_update};
use crate::ibt::{HEADER_LEN, IbtHeader, parse_var_headers};
use crate::source::{
    BoxFuture, ReplayCommand, ReplayPosition, SessionUpdate, SourceEvent, SourceKind,
    TelemetryError, TelemetrySource,
};

/// Playback speed limits (PLAT-34).
pub const MIN_SPEED: f64 = 0.5;
pub const MAX_SPEED: f64 = 8.0;

/// When playback falls this far behind its schedule (a stalled consumer, a
/// suspended machine), it re-anchors instead of bursting to catch up.
const MAX_LAG: Duration = Duration::from_secs(1);

/// Opens an `.ibt` file for replay. The file is read into memory once.
pub fn open(path: impl AsRef<Path>) -> Result<ReplaySource, TelemetryError> {
    ReplaySource::open(path.as_ref())
}

/// Plays an `.ibt` file as a [`TelemetrySource`].
///
/// Emits `Session` first, then one `Frame` per row, paced at the file's tick
/// rate × speed. A seek emits `Discontinuity` before the next frame. At the
/// end it emits `EndOfReplay` once and pauses; `Play` then restarts from the
/// beginning.
///
/// [`TelemetrySource::next_event`] is cancel-safe and never resolves while
/// paused, so the caller should race it against its command channel
/// (`tokio::select!`) and call [`TelemetrySource::control`] in between.
pub struct ReplaySource {
    reader: IbtReader,
    decoder: FrameDecoder,
    session: SessionUpdate,
    session_sent: bool,
    tick_rate: f64,
    total_frames: usize,
    speed: f64,
    paused: bool,
    ended: bool,
    pending: VecDeque<SourceEvent>,
    /// `(when, frame)`: frame `frame` is due at `when`; later frames follow
    /// at `1 / (tick_rate × speed)` intervals. `None` re-anchors on the next
    /// frame.
    anchor: Option<(Instant, usize)>,
}

impl ReplaySource {
    fn open(path: &Path) -> Result<Self, TelemetryError> {
        let label = file_label(path);
        let (header, layout, yaml) = read_prefix(path)
            .map_err(|err| TelemetryError::Unavailable(format!("cannot read {label}: {err}")))?;
        let reader = IbtReader::open(path)
            .map_err(|err| TelemetryError::Read(format!("cannot open {label}: {err}")))?;
        let decoder = FrameDecoder::new(layout, header.row_len());
        let raw = yaml.as_deref().map(decode_sim_text).unwrap_or_default();
        let session = session_update(raw, header.session_info_update);
        let tick_rate = reader.tick_rate();
        let total_frames = reader.total_frames();
        tracing::info!(
            file = %label,
            frames = total_frames,
            tick_rate,
            vars = decoder.catalog().len(),
            "opened replay"
        );
        Ok(Self {
            reader,
            decoder,
            session,
            session_sent: false,
            tick_rate,
            total_frames,
            speed: 1.0,
            paused: false,
            ended: false,
            pending: VecDeque::new(),
            anchor: None,
        })
    }

    /// Instant at which `frame` is due, anchoring the schedule if needed.
    fn due(&mut self, frame: usize) -> Instant {
        let now = Instant::now();
        let (start, first) = *self.anchor.get_or_insert((now, frame));
        let period = 1.0 / (self.tick_rate * self.speed);
        let offset = frame.saturating_sub(first) as f64 * period;
        let due = start + Duration::from_secs_f64(offset);
        if due + MAX_LAG < now {
            self.anchor = Some((now, frame));
            return now;
        }
        due
    }

    fn seek_to(&mut self, frame: usize) -> Result<(), TelemetryError> {
        if self.total_frames > 0 {
            let frame = frame.min(self.total_frames - 1);
            self.reader
                .seek_to_frame(frame)
                .map_err(|err| TelemetryError::Read(format!("seek failed: {err}")))?;
        }
        self.ended = false;
        self.anchor = None;
        self.pending.push_back(SourceEvent::Discontinuity);
        Ok(())
    }

    /// Queues the frame at the current position, as a paused seek's picture:
    /// a paused replay emits nothing else, so widgets would keep showing the
    /// moment before the seek until Play. Play then goes on from the next
    /// frame, as it does after any frame.
    fn queue_still(&mut self) -> Result<(), TelemetryError> {
        let frame = self.reader.current_frame();
        match self.reader.read_next_frame() {
            Ok(Some((row, _, _))) => {
                let mut decoded = self.decoder.decode(&row);
                decoded.player.session_info_update = self.session.revision;
                self.pending
                    .push_back(SourceEvent::Frame(Box::new(decoded)));
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(err) => Err(TelemetryError::Read(format!(
                "replay row {frame} is unreadable: {err}"
            ))),
        }
    }

    async fn next(&mut self) -> Result<Option<SourceEvent>, TelemetryError> {
        // Everything above the `sleep_until` is idempotent and everything
        // below it runs without awaiting, so dropping this future (the
        // caller's select! picked a command) loses nothing.
        if !self.session_sent {
            self.session_sent = true;
            return Ok(Some(SourceEvent::Session(self.session.clone())));
        }
        if let Some(event) = self.pending.pop_front() {
            return Ok(Some(event));
        }
        if self.paused {
            return std::future::pending().await;
        }
        let frame = self.reader.current_frame();
        if frame >= self.total_frames {
            self.ended = true;
            self.paused = true;
            self.anchor = None;
            return Ok(Some(SourceEvent::EndOfReplay));
        }
        let due = self.due(frame);
        tokio::time::sleep_until(due).await;
        match self.reader.read_next_frame() {
            Ok(Some((row, _, _))) => {
                let mut decoded = self.decoder.decode(&row);
                decoded.player.session_info_update = self.session.revision;
                Ok(Some(SourceEvent::Frame(Box::new(decoded))))
            }
            Ok(None) => {
                self.ended = true;
                self.paused = true;
                self.anchor = None;
                Ok(Some(SourceEvent::EndOfReplay))
            }
            Err(err) => Err(TelemetryError::Read(format!(
                "replay row {frame} is unreadable: {err}"
            ))),
        }
    }
}

impl TelemetrySource for ReplaySource {
    fn kind(&self) -> SourceKind {
        SourceKind::Replay
    }

    fn next_event(&mut self) -> BoxFuture<'_, Result<Option<SourceEvent>, TelemetryError>> {
        Box::pin(self.next())
    }

    fn control(&mut self, command: ReplayCommand) -> Result<(), TelemetryError> {
        match command {
            ReplayCommand::Play => {
                if self.ended {
                    self.seek_to(0)?;
                }
                self.paused = false;
                self.anchor = None;
            }
            ReplayCommand::Pause => {
                self.paused = true;
                self.anchor = None;
            }
            ReplayCommand::Seek(fraction) => {
                let fraction = if fraction.is_finite() {
                    fraction.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let frame = (fraction * self.total_frames as f64).floor() as usize;
                self.seek_to(frame)?;
                if self.paused {
                    self.queue_still()?;
                }
            }
            ReplayCommand::Speed(speed) => {
                if speed.is_finite() {
                    self.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
                    self.anchor = None;
                }
            }
        }
        Ok(())
    }

    fn position(&self) -> Option<ReplayPosition> {
        Some(ReplayPosition {
            current_s: self.reader.current_frame() as f64 / self.tick_rate,
            duration_s: self.total_frames as f64 / self.tick_rate,
            speed: self.speed,
            paused: self.paused,
        })
    }
}

/// File name only: full paths can contain the OS user name.
fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || "replay file".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

type Prefix = (IbtHeader, Vec<crate::decode::VarLayout>, Option<Vec<u8>>);

/// Reads the header, the variable table and the raw session YAML.
fn read_prefix(path: &Path) -> std::io::Result<Prefix> {
    let invalid = |msg: String| std::io::Error::new(std::io::ErrorKind::InvalidData, msg);
    let mut file = File::open(path)?;
    let mut head = [0u8; HEADER_LEN];
    file.read_exact(&mut head)?;
    let header = IbtHeader::parse(&head).map_err(|err| invalid(err.to_string()))?;

    let layout = match header.var_headers_range() {
        Some(range) => parse_var_headers(&read_range(&mut file, range.start, range.len())?),
        None => return Err(invalid("variable table is out of range".to_owned())),
    };
    let yaml = match header.session_info_range() {
        Some(range) => Some(read_range(&mut file, range.start, range.len())?),
        None => None,
    };
    Ok((header, layout, yaml))
}

fn read_range(file: &mut File, start: usize, len: usize) -> std::io::Result<Vec<u8>> {
    let start = u64::try_from(start).map_err(std::io::Error::other)?;
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::with_capacity(len);
    file.take(u64::try_from(len).map_err(std::io::Error::other)?)
        .read_to_end(&mut buf)?;
    if buf.len() != len {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "file is truncated",
        ));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempFile, sample_ibt};
    use slipstream_model::input::TelemetryFrame;

    fn replay(frames: usize) -> (TempFile, ReplaySource) {
        let file = TempFile::with_bytes("replay", &sample_ibt(frames).build()).expect("temp file");
        let source = open(file.path()).expect("opens");
        (file, source)
    }

    async fn next(source: &mut ReplaySource) -> SourceEvent {
        source
            .next_event()
            .await
            .expect("no error")
            .expect("not ended")
    }

    async fn next_frame(source: &mut ReplaySource) -> Box<TelemetryFrame> {
        match next(source).await {
            SourceEvent::Frame(frame) => frame,
            other => panic!("expected a frame, got {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn session_first_then_frames_in_order() {
        let (_file, mut source) = replay(5);
        assert_eq!(source.kind(), SourceKind::Replay);
        match next(&mut source).await {
            SourceEvent::Session(update) => {
                assert_eq!(update.revision, 1);
                assert_eq!(update.info.driver_info.drivers.len(), 3);
                assert_eq!(update.info.weekend_info.track_id, 999);
                assert!(update.raw.contains("SessionInfo:"));
            }
            other => panic!("expected the session first, got {other:?}"),
        }
        for k in 0..5 {
            let frame = next_frame(&mut source).await;
            assert_eq!(frame.player.session_tick, k);
            assert_eq!(frame.player.session_info_update, 1);
        }
        assert!(matches!(next(&mut source).await, SourceEvent::EndOfReplay));
    }

    #[tokio::test(start_paused = true)]
    async fn paced_at_tick_rate_times_speed() {
        let (_file, mut source) = replay(40);
        next(&mut source).await; // session
        let mut stamps = Vec::new();
        for _ in 0..10 {
            next_frame(&mut source).await;
            stamps.push(Instant::now());
        }
        let period = (stamps[9] - stamps[0]).as_secs_f64() / 9.0;
        assert!((period - 1.0 / 60.0).abs() < 1e-3, "period {period}");

        source.control(ReplayCommand::Speed(2.0)).expect("speed");
        let mut stamps = Vec::new();
        for _ in 0..10 {
            next_frame(&mut source).await;
            stamps.push(Instant::now());
        }
        let period = (stamps[9] - stamps[0]).as_secs_f64() / 9.0;
        assert!((period - 1.0 / 120.0).abs() < 1e-3, "period {period}");

        source.control(ReplayCommand::Speed(100.0)).expect("speed");
        assert_eq!(source.position().map(|p| p.speed), Some(MAX_SPEED));
        source.control(ReplayCommand::Speed(0.1)).expect("speed");
        assert_eq!(source.position().map(|p| p.speed), Some(MIN_SPEED));
    }

    #[tokio::test(start_paused = true)]
    async fn seek_emits_discontinuity_then_jumps() {
        let (_file, mut source) = replay(100);
        next(&mut source).await; // session
        next_frame(&mut source).await;
        source.control(ReplayCommand::Seek(0.5)).expect("seek");
        assert!(matches!(
            next(&mut source).await,
            SourceEvent::Discontinuity
        ));
        assert_eq!(next_frame(&mut source).await.player.session_tick, 50);
        let position = source.position().expect("replay has a position");
        assert!((position.current_s - 51.0 / 60.0).abs() < 1e-9);
        assert!((position.duration_s - 100.0 / 60.0).abs() < 1e-9);

        source.control(ReplayCommand::Seek(f64::NAN)).expect("seek");
        assert!(matches!(
            next(&mut source).await,
            SourceEvent::Discontinuity
        ));
        assert_eq!(next_frame(&mut source).await.player.session_tick, 0);

        source.control(ReplayCommand::Seek(7.0)).expect("seek");
        assert!(matches!(
            next(&mut source).await,
            SourceEvent::Discontinuity
        ));
        assert_eq!(next_frame(&mut source).await.player.session_tick, 99);
        assert!(matches!(next(&mut source).await, SourceEvent::EndOfReplay));
    }

    #[tokio::test(start_paused = true)]
    async fn pause_blocks_and_play_resumes() {
        let (_file, mut source) = replay(10);
        next(&mut source).await; // session
        next_frame(&mut source).await;
        source.control(ReplayCommand::Pause).expect("pause");
        assert_eq!(source.position().map(|p| p.paused), Some(true));
        let waited = tokio::time::timeout(Duration::from_secs(60), source.next_event()).await;
        assert!(waited.is_err(), "a paused replay yields nothing");
        source.control(ReplayCommand::Play).expect("play");
        assert_eq!(next_frame(&mut source).await.player.session_tick, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn paused_seek_shows_the_new_moment_once() {
        let (_file, mut source) = replay(100);
        next(&mut source).await; // session
        next_frame(&mut source).await;
        source.control(ReplayCommand::Pause).expect("pause");
        source.control(ReplayCommand::Seek(0.5)).expect("seek");
        assert!(matches!(
            next(&mut source).await,
            SourceEvent::Discontinuity
        ));
        assert_eq!(next_frame(&mut source).await.player.session_tick, 50);
        let waited = tokio::time::timeout(Duration::from_secs(60), source.next_event()).await;
        assert!(waited.is_err(), "still paused after the seek");
        source.control(ReplayCommand::Play).expect("play");
        assert_eq!(next_frame(&mut source).await.player.session_tick, 51);
    }

    #[tokio::test(start_paused = true)]
    async fn end_pauses_and_play_restarts() {
        let (_file, mut source) = replay(2);
        next(&mut source).await; // session
        next_frame(&mut source).await;
        next_frame(&mut source).await;
        assert!(matches!(next(&mut source).await, SourceEvent::EndOfReplay));
        assert_eq!(source.position().map(|p| p.paused), Some(true));
        let waited = tokio::time::timeout(Duration::from_secs(60), source.next_event()).await;
        assert!(waited.is_err(), "the replay stays paused at the end");

        source.control(ReplayCommand::Play).expect("play");
        assert!(matches!(
            next(&mut source).await,
            SourceEvent::Discontinuity
        ));
        assert_eq!(next_frame(&mut source).await.player.session_tick, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelled_wait_loses_no_frame() {
        let (_file, mut source) = replay(10);
        next(&mut source).await; // session
        next_frame(&mut source).await;
        // Cancel the wait for frame 1 half-way through its period.
        let cancelled = tokio::time::timeout(Duration::from_millis(5), source.next_event()).await;
        assert!(cancelled.is_err());
        assert_eq!(next_frame(&mut source).await.player.session_tick, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn latin1_session_yaml_is_decoded() {
        let yaml = b"---\nDriverInfo:\n DriverCarIdx: 0\n Drivers:\n - CarIdx: 0\n   UserName: Jos\xe9 P\xe9rez\n";
        let mut builder = sample_ibt(1).session_yaml(yaml.to_vec());
        builder.frame(|_| {});
        let file = TempFile::with_bytes("latin1", &builder.build()).expect("temp file");
        let mut source = open(file.path()).expect("opens");
        match next(&mut source).await {
            SourceEvent::Session(update) => {
                let driver = update.info.driver(0).expect("driver 0");
                assert_eq!(driver.user_name, "José Pérez");
            }
            other => panic!("expected the session first, got {other:?}"),
        }
    }

    #[test]
    fn missing_or_corrupt_files_are_errors() {
        let missing = open("this-file-does-not-exist.ibt");
        assert!(matches!(missing, Err(TelemetryError::Unavailable(_))));
        let file = TempFile::with_bytes("corrupt", b"not an ibt file at all").expect("temp file");
        assert!(open(file.path()).is_err());
    }
}
