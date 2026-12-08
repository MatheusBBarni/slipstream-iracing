//! Live iRacing adapter (Windows only).
//!
//! Wraps pitwall's low-level memory-map connection (`pitwall::WindowsConnection`)
//! rather than its `LiveConnection`, because the latter only publishes a
//! parsed pitwall `SessionInfo` (no raw YAML, and none at all when the YAML
//! is not UTF-8), panics in `subscribe` when a typed frame does not match
//! the schema, and waits up to five minutes for a session. Read-only
//! (NFR-20): nothing here writes to the sim or sends broadcast messages.
//!
//! On other platforms [`connect`] returns
//! [`TelemetryError::UnsupportedPlatform`].

use crate::source::{BoxFuture, SourceEvent, SourceKind, TelemetryError, TelemetrySource};

/// Connects to a running sim. Fails fast with
/// [`TelemetryError::Unavailable`] when iRacing is not running or not in a
/// session, so the service can poll every second (PLAT-01, NFR-07).
pub async fn connect() -> Result<LiveSource, TelemetryError> {
    imp::connect()
}

/// A live iRacing connection as a [`TelemetrySource`].
///
/// Emits `Session` first, again whenever the `SessionInfoUpdate` counter
/// changes, and one `Frame` per sim tick (60 Hz). When the sim closes it
/// returns `Ok(None)`; reconnect with [`connect`]. `next_event` is
/// cancel-safe.
pub struct LiveSource {
    inner: imp::Inner,
}

impl TelemetrySource for LiveSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Live
    }

    fn next_event(&mut self) -> BoxFuture<'_, Result<Option<SourceEvent>, TelemetryError>> {
        Box::pin(self.inner.next())
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::time::{Duration, Instant};

    use pitwall::{WaitResult, WindowsConnection};
    use tokio::task::JoinHandle;

    use super::LiveSource;
    use crate::decode::{FrameDecoder, decode_sim_text, layout_from_pitwall, session_update};
    use crate::source::{SourceEvent, TelemetryError};

    /// `irsdk_StatusField::irsdk_stConnected`.
    const STATUS_CONNECTED: i32 = 1;
    /// How long one blocking wait for the data-valid event may take before
    /// the loop re-checks the connection and the session counter.
    const WAIT: Duration = Duration::from_millis(100);
    /// Upper bound for the session YAML; anything larger is a corrupt header.
    const MAX_SESSION_LEN: usize = 16 * 1024 * 1024;
    /// With no new tick for this long the sim is gone, even if its status bit
    /// is still set: a killed or crashed iRacing never clears it, and the
    /// mapping stays alive while we hold it. The SDK uses the same 30 s rule.
    const STALE_AFTER: Duration = Duration::from_secs(30);
    /// The tick a stale connection stopped at, so a reconnect to the same
    /// dead mapping is refused until the tick moves. `i64::MIN` means none.
    static STALE_TICK: AtomicI64 = AtomicI64::new(i64::MIN);

    /// The newest tick count across the sim's rotating buffers.
    fn latest_tick(conn: &WindowsConnection) -> i32 {
        let header = conn.header();
        let count = usize::try_from(header.num_buf)
            .unwrap_or(0)
            .min(header.var_buf.len());
        header.var_buf[..count]
            .iter()
            .map(|b| b.tick_count)
            .max()
            .unwrap_or(0)
    }

    pub(super) fn connect() -> Result<LiveSource, TelemetryError> {
        let conn = WindowsConnection::try_connect().map_err(|err| {
            TelemetryError::Unavailable(format!("iRacing is not running ({err})"))
        })?;
        if conn.header().status & STATUS_CONNECTED == 0 {
            return Err(TelemetryError::Unavailable(
                "iRacing is not in a session".to_owned(),
            ));
        }
        let tick = latest_tick(&conn);
        if STALE_TICK.load(Ordering::Relaxed) == i64::from(tick) {
            return Err(TelemetryError::Unavailable(
                "iRacing stopped sending data".to_owned(),
            ));
        }
        STALE_TICK.store(i64::MIN, Ordering::Relaxed);
        let (decoder, layout_key) = build_decoder(&conn);
        tracing::info!(
            vars = decoder.catalog().len(),
            tick_rate = conn.header().tick_rate,
            "connected to iRacing"
        );
        Ok(LiveSource {
            inner: Inner {
                conn: Arc::new(conn),
                wait: None,
                decoder,
                layout_key,
                session_revision: None,
                row: Vec::new(),
                last_tick: tick,
                last_tick_at: Instant::now(),
            },
        })
    }

    /// Header fields that change when the variable layout changes.
    type LayoutKey = (i32, i32, i32);

    fn layout_key(conn: &WindowsConnection) -> LayoutKey {
        let h = conn.header();
        (h.num_vars, h.var_header_offset, h.buf_len)
    }

    fn build_decoder(conn: &WindowsConnection) -> (FrameDecoder, LayoutKey) {
        let vars = conn.get_variables();
        let row_len = usize::try_from(conn.header().buf_len).unwrap_or(0);
        let decoder = FrameDecoder::new(layout_from_pitwall(vars.iter()), row_len);
        (decoder, layout_key(conn))
    }

    pub(super) struct Inner {
        /// Shared with an in-flight blocking wait, so the event handle the
        /// wait blocks on stays open until the wait returns, even when the
        /// source is dropped mid-wait.
        conn: Arc<WindowsConnection>,
        wait: Option<JoinHandle<pitwall::Result<WaitResult>>>,
        decoder: FrameDecoder,
        layout_key: LayoutKey,
        session_revision: Option<i32>,
        /// Reused copy of the latest row.
        row: Vec<u8>,
        /// The newest tick seen, and when it last moved.
        last_tick: i32,
        last_tick_at: Instant,
    }

    impl Inner {
        pub(super) async fn next(&mut self) -> Result<Option<SourceEvent>, TelemetryError> {
            loop {
                // Cancel-safe: the handle stays in `self` until it completes.
                if let Some(wait) = self.wait.as_mut() {
                    let outcome = wait.await;
                    self.wait = None;
                    match outcome {
                        Ok(Ok(_)) => {}
                        Ok(Err(err)) => {
                            return Err(TelemetryError::Disconnected(format!(
                                "waiting for iRacing data failed: {err}"
                            )));
                        }
                        Err(err) => {
                            return Err(TelemetryError::Disconnected(format!(
                                "the wait task failed: {err}"
                            )));
                        }
                    }
                }

                if self.conn.header().status & STATUS_CONNECTED == 0 {
                    tracing::info!("iRacing closed the session");
                    return Ok(None);
                }

                let tick = latest_tick(&self.conn);
                if tick != self.last_tick {
                    self.last_tick = tick;
                    self.last_tick_at = Instant::now();
                } else if self.last_tick_at.elapsed() >= STALE_AFTER {
                    tracing::info!("no data from iRacing for 30 s; treating it as closed");
                    STALE_TICK.store(i64::from(tick), Ordering::Relaxed);
                    return Ok(None);
                }

                if let Some(update) = self.poll_session() {
                    return Ok(Some(update));
                }

                // Frames only after the first session update.
                if self.session_revision.is_some()
                    && let Some(frame) = self.poll_frame()
                {
                    return Ok(Some(frame));
                }

                let conn = Arc::clone(&self.conn);
                self.wait = Some(tokio::task::spawn_blocking(move || {
                    conn.wait_for_update(WAIT)
                }));
            }
        }

        /// A new session YAML revision, if the counter moved and the text
        /// was stable while it was copied.
        fn poll_session(&mut self) -> Option<SourceEvent> {
            let revision = self.conn.header().session_info_update;
            if self.session_revision == Some(revision) {
                return None;
            }
            let bytes = session_bytes(&self.conn)?;
            if self.conn.header().session_info_update != revision {
                // The sim rewrote the YAML while we copied it; retry next loop.
                return None;
            }
            self.session_revision = Some(revision);
            let raw = decode_sim_text(&bytes);
            tracing::debug!(revision, bytes = raw.len(), "session YAML updated");
            Some(SourceEvent::Session(session_update(raw, revision)))
        }

        fn poll_frame(&mut self) -> Option<SourceEvent> {
            let Some(conn) = Arc::get_mut(&mut self.conn) else {
                // Unreachable: a pending wait is always awaited first.
                return None;
            };
            let key = layout_key(conn);
            if key != self.layout_key {
                let (decoder, key) = build_decoder(conn);
                tracing::info!(vars = decoder.catalog().len(), "variable layout changed");
                self.decoder = decoder;
                self.layout_key = key;
            }
            let latest = conn.find_latest_buffer(conn.header());
            let tick = conn.header().var_buf.get(latest)?.tick_count;
            let data = conn.get_new_data()?;
            self.row.clear();
            self.row.extend_from_slice(data);
            // The sim rotates through several buffers, so the one we copied
            // is only rewritten if we fell a full rotation behind.
            if conn.header().var_buf.get(latest).map(|b| b.tick_count) != Some(tick) {
                tracing::trace!("row changed while copying; skipped");
                return None;
            }
            let mut frame = self.decoder.decode(&self.row);
            frame.player.session_info_update = self.session_revision.unwrap_or_default();
            Some(SourceEvent::Frame(Box::new(frame)))
        }
    }

    /// Copies the raw session YAML bytes out of the memory map.
    ///
    /// pitwall's `session_info()` returns `None` for YAML that is not UTF-8,
    /// which is the sim's default encoding (iso-8859-1) as soon as one name
    /// has an accent, so the bytes are read here and decoded by
    /// [`decode_sim_text`].
    fn session_bytes(conn: &WindowsConnection) -> Option<Vec<u8>> {
        let header = conn.header();
        let len = usize::try_from(header.session_info_len)
            .ok()
            .filter(|len| (1..=MAX_SESSION_LEN).contains(len))?;
        let offset = usize::try_from(header.session_info_offset)
            .ok()
            .filter(|offset| *offset >= std::mem::size_of::<pitwall::windows::IRSDKHeader>())?;
        let base = std::ptr::from_ref(header).cast::<u8>();
        // SAFETY: `header` is the start of the sim's read-only memory map,
        // which pitwall keeps mapped for as long as `conn` lives. The sim
        // places the session string at `session_info_offset` with length
        // `session_info_len` inside that mapping; this is the same read
        // pitwall's own `session_info()` performs, bounded by a sanity cap.
        // The bytes are copied out immediately and never written.
        let bytes = unsafe { std::slice::from_raw_parts(base.add(offset), len) };
        Some(bytes.to_vec())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::LiveSource;
    use crate::source::{SourceEvent, TelemetryError};

    pub(super) fn connect() -> Result<LiveSource, TelemetryError> {
        Err(TelemetryError::UnsupportedPlatform)
    }

    /// Uninhabited: a `LiveSource` cannot exist off Windows.
    pub(super) struct Inner {
        never: std::convert::Infallible,
    }

    impl Inner {
        pub(super) async fn next(&mut self) -> Result<Option<SourceEvent>, TelemetryError> {
            match self.never {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Without a running sim, connect must fail at once so the service can
    /// poll every second (NFR-07). With a sim running it may connect.
    #[tokio::test]
    async fn connect_fails_fast_without_the_sim() {
        let start = Instant::now();
        let result = connect().await;
        assert!(start.elapsed() < Duration::from_secs(1));
        let on_windows = cfg!(windows);
        let expected = match result {
            Ok(source) => source.kind() == SourceKind::Live,
            Err(TelemetryError::Unavailable(_)) => on_windows,
            Err(TelemetryError::UnsupportedPlatform) => !on_windows,
            Err(other) => panic!("unexpected error: {other}"),
        };
        assert!(expected);
    }
}
