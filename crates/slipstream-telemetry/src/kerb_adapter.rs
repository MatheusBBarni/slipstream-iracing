//! kerb fallback adapter (Windows, feature `kerb`).
//!
//! Kept compiling in CI as the escape hatch if pitwall goes unmaintained
//! (PRD "Technology decisions"). kerb's connection is not `Send` and has no
//! reconnect, so it lives on its own std thread, which forwards events over
//! a channel and exits when the sim closes or the source is dropped. Its
//! by-name variable snapshot is packed into a row of our own layout and
//! decoded by the shared [`FrameDecoder`], so the SDK-name mapping is the
//! same as for pitwall.
//!
//! Only the read side of kerb is used: never `kerb::iracing::broadcast`
//! (NFR-20).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kerb::iracing::IRsdkConnection;
use kerb::{ReadResult, TelemetryValue};
use slipstream_model::input::{VarKind, VarMeta};
use tokio::sync::{mpsc, oneshot};

use crate::decode::{FrameDecoder, VarLayout, kind_size, session_update};
use crate::source::{BoxFuture, SourceEvent, SourceKind, TelemetryError, TelemetrySource};

/// Frames buffered between the kerb thread and the consumer. When full,
/// new frames are dropped (slow consumers skip frames, never queue them).
const QUEUE: usize = 4;
/// Longest blocking read before the thread re-checks its stop flag.
const READ_TIMEOUT_MS: u32 = 100;

type EventResult = Result<SourceEvent, TelemetryError>;

/// Connects through kerb. Fails fast when iRacing is not running.
pub async fn connect() -> Result<KerbSource, TelemetryError> {
    let (ready_tx, ready_rx) = oneshot::channel();
    let (events_tx, events_rx) = mpsc::channel(QUEUE);
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("slipstream-kerb".to_owned())
        .spawn(move || run(ready_tx, &events_tx, &thread_stop))
        .map_err(|err| {
            TelemetryError::Unavailable(format!("cannot start the kerb thread: {err}"))
        })?;
    match ready_rx.await {
        Ok(Ok(())) => Ok(KerbSource {
            events: events_rx,
            stop,
        }),
        Ok(Err(err)) => Err(err),
        Err(_) => Err(TelemetryError::Unavailable(
            "the kerb thread exited before connecting".to_owned(),
        )),
    }
}

/// A kerb connection as a [`TelemetrySource`]. Same event contract as the
/// pitwall live source: `Session` first, `Frame`s at the sim rate,
/// `Ok(None)` when the sim closes.
pub struct KerbSource {
    events: mpsc::Receiver<EventResult>,
    stop: Arc<AtomicBool>,
}

impl Drop for KerbSource {
    fn drop(&mut self) {
        // The thread sees the flag within one read timeout and exits; it is
        // not joined so a drop never blocks the runtime.
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl TelemetrySource for KerbSource {
    fn kind(&self) -> SourceKind {
        SourceKind::Live
    }

    fn next_event(&mut self) -> BoxFuture<'_, Result<Option<SourceEvent>, TelemetryError>> {
        Box::pin(async move {
            match self.events.recv().await {
                Some(Ok(event)) => Ok(Some(event)),
                Some(Err(err)) => Err(err),
                None => Ok(None),
            }
        })
    }
}

fn run(
    ready: oneshot::Sender<Result<(), TelemetryError>>,
    events: &mpsc::Sender<EventResult>,
    stop: &AtomicBool,
) {
    let conn = match IRsdkConnection::connect() {
        Ok(conn) => conn,
        Err(err) => {
            let _ = ready.send(Err(TelemetryError::Unavailable(format!(
                "iRacing is not running ({err})"
            ))));
            return;
        }
    };
    if matches!(conn.read_frame(0), ReadResult::Disconnected) {
        let _ = ready.send(Err(TelemetryError::Unavailable(
            "iRacing is not in a session".to_owned(),
        )));
        return;
    }
    let mut packer = RowPacker::new(&conn.var_list_snapshot());
    if ready.send(Ok(())).is_err() {
        return;
    }
    tracing::info!(
        vars = packer.decoder.catalog().len(),
        "connected to iRacing through kerb"
    );

    let mut revision = None;
    while !stop.load(Ordering::Relaxed) {
        match conn.read_frame(READ_TIMEOUT_MS) {
            ReadResult::Frame(_) => {}
            ReadResult::NotReady => continue,
            ReadResult::Disconnected => {
                tracing::info!("iRacing closed the session (kerb)");
                return;
            }
        }

        let current = conn.session_info_update();
        if revision != Some(current)
            && let Some(yaml) = conn.session_yaml()
        {
            revision = Some(current);
            let update = session_update(yaml, current);
            if events
                .blocking_send(Ok(SourceEvent::Session(update)))
                .is_err()
            {
                return;
            }
        }
        let Some(revision) = revision else { continue };

        packer.pack(&conn.telemetry_snapshot());
        let mut frame = packer.decoder.decode(&packer.row);
        frame.player.session_info_update = revision;
        match events.try_send(Ok(SourceEvent::Frame(Box::new(frame)))) {
            Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => {}
            Err(mpsc::error::TrySendError::Closed(_)) => return,
        }
    }
}

/// Packs kerb's by-name snapshot into a row of our own layout.
struct RowPacker {
    slots: Vec<VarLayout>,
    row: Vec<u8>,
    decoder: FrameDecoder,
}

impl RowPacker {
    fn new(vars: &[kerb::VarMeta]) -> Self {
        let mut vars: Vec<&kerb::VarMeta> = vars.iter().collect();
        vars.sort_by(|a, b| a.name.cmp(&b.name));
        let mut slots = Vec::with_capacity(vars.len());
        let mut row_len = 0usize;
        for var in vars {
            let Some(kind) = kind_from_name(var.type_name) else {
                continue;
            };
            let count = usize::try_from(var.count).unwrap_or(0).max(1);
            let align = kind_size(kind);
            let offset = row_len.div_ceil(align) * align;
            let meta = VarMeta::new(var.name.clone(), var.unit.clone(), kind)
                .with_description(var.desc.clone())
                .with_count(count);
            let layout = VarLayout::new(meta, offset);
            row_len = offset + layout.byte_len();
            slots.push(layout);
        }
        let decoder = FrameDecoder::new(slots.clone(), row_len);
        Self {
            slots,
            row: vec![0; row_len],
            decoder,
        }
    }

    fn pack(&mut self, values: &HashMap<String, TelemetryValue>) {
        self.row.fill(0);
        for slot in &self.slots {
            if let Some(value) = values.get(&slot.meta.name) {
                write_value(&mut self.row, slot, value);
            }
        }
    }
}

fn kind_from_name(name: &str) -> Option<VarKind> {
    match name {
        "char" => Some(VarKind::Char),
        "bool" => Some(VarKind::Bool),
        "int" => Some(VarKind::Int),
        "bitfield" => Some(VarKind::Bitfield),
        "float" => Some(VarKind::Float),
        "double" => Some(VarKind::Double),
        _ => None,
    }
}

fn write_value(row: &mut [u8], slot: &VarLayout, value: &TelemetryValue) {
    let mut put = |ix: usize, bytes: &[u8]| {
        let size = kind_size(slot.meta.kind);
        if ix >= slot.meta.count || bytes.len() != size {
            return;
        }
        let at = slot.offset + ix * size;
        if let Some(dst) = row.get_mut(at..at + size) {
            dst.copy_from_slice(bytes);
        }
    };
    match value {
        TelemetryValue::Char(byte) => put(0, &[*byte]),
        TelemetryValue::String(text) | TelemetryValue::Text(text) => {
            for (ix, byte) in text.bytes().enumerate() {
                put(ix, &[byte]);
            }
        }
        TelemetryValue::Bool(v) => put(0, &[u8::from(*v)]),
        TelemetryValue::Int(v) => put(0, &v.to_le_bytes()),
        TelemetryValue::BitField(v) => put(0, &v.to_le_bytes()),
        TelemetryValue::Float(v) => put(0, &v.to_le_bytes()),
        TelemetryValue::Double(v) => put(0, &v.to_le_bytes()),
        TelemetryValue::BoolArray(vs) => {
            for (ix, v) in vs.iter().enumerate() {
                put(ix, &[u8::from(*v)]);
            }
        }
        TelemetryValue::IntArray(vs) => {
            for (ix, v) in vs.iter().enumerate() {
                put(ix, &v.to_le_bytes());
            }
        }
        TelemetryValue::FloatArray(vs) => {
            for (ix, v) in vs.iter().enumerate() {
                put(ix, &v.to_le_bytes());
            }
        }
        TelemetryValue::DoubleArray(vs) => {
            for (ix, v) in vs.iter().enumerate() {
                put(ix, &v.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::input::{MAX_CARS, TrackSurface};

    fn meta(name: &str, type_name: &'static str, count: u32) -> kerb::VarMeta {
        kerb::VarMeta {
            name: name.to_owned(),
            type_name,
            unit: String::new(),
            desc: String::new(),
            count,
        }
    }

    #[test]
    fn packs_kerb_values_into_frames() {
        let mut packer = RowPacker::new(&[
            meta("Speed", "float", 1),
            meta("Gear", "int", 1),
            meta("SessionFlags", "bitfield", 1),
            meta("SessionTime", "double", 1),
            meta("OnPitRoad", "bool", 1),
            meta("CarIdxTrackSurface", "int", 64),
            meta("CarIdxOnPitRoad", "bool", 64),
        ]);
        let mut surfaces = vec![-1; MAX_CARS];
        surfaces[5] = 3;
        let mut pit = vec![false; MAX_CARS];
        pit[5] = true;
        let values: HashMap<String, TelemetryValue> = [
            ("Speed", TelemetryValue::Float(33.5)),
            ("Gear", TelemetryValue::Int(4)),
            ("SessionFlags", TelemetryValue::BitField(0x8000_0000)),
            ("SessionTime", TelemetryValue::Double(12.25)),
            ("OnPitRoad", TelemetryValue::Bool(true)),
            ("CarIdxTrackSurface", TelemetryValue::IntArray(surfaces)),
            ("CarIdxOnPitRoad", TelemetryValue::BoolArray(pit)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        packer.pack(&values);
        let frame = packer.decoder.decode(&packer.row);
        assert_eq!(frame.player.speed, 33.5);
        assert_eq!(frame.player.gear, 4);
        assert_eq!(frame.player.session_flags, 0x8000_0000);
        assert_eq!(frame.player.session_time, 12.25);
        assert!(frame.player.on_pit_road);
        assert_eq!(frame.field.track_surface[5], TrackSurface::OnTrack);
        assert!(frame.field.on_pit_road[5]);
        assert_eq!(frame.player.fuel_level, None);
    }
}
