//! End-to-end replay over a whole `.ibt` file: the mock race is written in
//! the sim's layout, read back through `ReplaySource` and the decoder, and
//! must give the same frames and the same derived snapshots as the mock fed
//! straight into the engine. This covers the replay path until real,
//! anonymised fixtures exist (fixtures/README.md).

use slipstream_model::DerivationEngine;
use slipstream_model::RaceSnapshot;
use slipstream_model::snapshot::Connection;
use slipstream_telemetry::test_support::{TempFile, record_mock_race};
use slipstream_telemetry::{
    FrameDecoder, ReplayCommand, SourceEvent, TelemetrySource, open_replay,
};

/// Long enough for the standing start, the first laps and lap timing.
const SECONDS: f64 = 200.0;

fn yaml(snapshot: &RaceSnapshot) -> String {
    serde_yaml_ng::to_string(snapshot).unwrap_or_else(|err| unreachable!("{err}"))
}

#[test]
fn decoded_rows_match_the_mock_frames() {
    let (builder, frames) = record_mock_race(11, SECONDS);
    assert_eq!(builder.frames().len(), frames.len());
    let decoder = FrameDecoder::new(builder.layout(), builder.row_len());
    for (ix, (row, frame)) in builder.frames().iter().zip(&frames).enumerate() {
        let mut decoded = decoder.decode(row);
        // The revision comes from the file header, not a row variable; the
        // replay source sets it.
        decoded.player.session_info_update = frame.player.session_info_update;
        if decoded.player != frame.player {
            let (a, b) = (
                format!("{:#?}", decoded.player),
                format!("{:#?}", frame.player),
            );
            let line = a.lines().zip(b.lines()).find(|(x, y)| x != y);
            unreachable!("player differs at row {ix}: decoded vs mock {line:?}");
        }
        assert_eq!(decoded.field, frame.field, "field differs at row {ix}");
    }
}

#[tokio::test(start_paused = true)]
async fn replayed_file_derives_the_same_race() {
    let (builder, frames) = record_mock_race(11, SECONDS);
    let file = TempFile::with_bytes("mock-race", &builder.build())
        .unwrap_or_else(|err| unreachable!("{err}"));
    let mut source = open_replay(file.path()).unwrap_or_else(|err| unreachable!("{err}"));
    source
        .control(ReplayCommand::Speed(8.0))
        .unwrap_or_else(|err| unreachable!("{err}"));

    let session = slipstream_telemetry::mock::MockSim::new(11).session();
    let mut direct = DerivationEngine::default();
    direct.set_session(session.info.clone(), Some(session.raw.clone()));
    let mut replayed = DerivationEngine::default();

    let mut ix = 0;
    let mut checked = 0;
    loop {
        let event = source
            .next_event()
            .await
            .unwrap_or_else(|err| unreachable!("{err}"));
        match event {
            Some(SourceEvent::Session(update)) => {
                assert_eq!(update.raw, session.raw, "session YAML differs");
                replayed.set_session(update.info, Some(update.raw));
            }
            Some(SourceEvent::Frame(frame)) => {
                let Some(expected) = frames.get(ix) else {
                    unreachable!("more frames than recorded");
                };
                let a = direct.process(expected, Connection::Replay);
                let b = replayed.process(&frame, Connection::Replay);
                // Every simulated second, compare the whole derived state.
                if ix % 60 == 0 {
                    assert_eq!(yaml(&a), yaml(&b), "snapshot differs at frame {ix}");
                    checked += 1;
                }
                ix += 1;
            }
            Some(SourceEvent::EndOfReplay) | None => break,
            Some(SourceEvent::Discontinuity) => unreachable!("no seek was asked for"),
        }
    }
    assert_eq!(ix, frames.len());
    assert!(checked >= 199, "compared {checked} snapshots");
}
