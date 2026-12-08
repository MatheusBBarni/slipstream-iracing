//! Soak test (NFR-10): hours of replayed races through the derivation engine
//! and every widget's presentation, without a window.
//!
//! The run fails when a widget panics (caught at the widget boundary, NFR-11)
//! or when the live heap at the end of the run is more than `--max-growth`
//! above the heap after warm-up (PRD "Test strategy": 10 h without crash or
//! memory growth > 10%).
//!
//! Sources run on a paused tokio clock, so ten simulated hours take minutes:
//!
//! ```text
//! cargo run --release -p soak -- --hours 10
//! cargo run --release -p soak -- --hours 10 --ibt fixtures/a.ibt --ibt fixtures/b.ibt
//! ```
//!
//! Without `--ibt` it drives the deterministic mock simulator. With one or
//! more `.ibt` files it loops them in turn. `--mock-ibt` writes the first
//! minutes of the mock race as an `.ibt` file and loops that, which runs the
//! replay path (file, decoder) while there are no real fixtures.

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};

use slipstream_config::{MonitorKey, Profile, Units, WidgetKind};
use slipstream_model::DerivationEngine;
use slipstream_model::snapshot::Connection;
use slipstream_telemetry::mock::MockSource;
use slipstream_telemetry::test_support::{TempFile, record_mock_race};
use slipstream_telemetry::{ReplayCommand, SourceEvent, TelemetrySource, open_replay};
use slipstream_widgets::widget::{HeadlessWidget, PresentEnv, default_hz, model_units};
use slipstream_widgets::widgets::ddu::DduLibrary;

/// Counts live heap bytes, so growth is measured the same way on every OS.
struct CountingAlloc;

static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards to `System` with the caller's arguments and
// only adds bookkeeping on an atomic counter.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            LIVE.fetch_add(new_size, Ordering::Relaxed);
        }
        new
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Telemetry ticks per simulated second (iRacing and the mock both run 60 Hz).
const TICK_HZ: u64 = 60;
/// One heap sample per simulated minute.
const SAMPLE_EVERY: u64 = TICK_HZ * 60;

#[derive(Debug)]
struct Args {
    hours: f64,
    seed: u64,
    max_growth: f64,
    ibt: Vec<PathBuf>,
    mock_ibt: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        hours: 10.0,
        seed: 7,
        max_growth: 0.10,
        ibt: Vec::new(),
        mock_ibt: false,
    };
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--hours" => parsed.hours = number(&value()?)?,
            "--seed" => {
                parsed.seed = value()?
                    .parse()
                    .map_err(|_| "--seed must be an integer".to_owned())?;
            }
            "--max-growth" => parsed.max_growth = number(&value()?)?,
            "--ibt" => parsed.ibt.push(PathBuf::from(value()?)),
            "--mock-ibt" => parsed.mock_ibt = true,
            "-h" | "--help" => {
                return Err(
                    "usage: soak [--hours H] [--seed N] [--max-growth F] [--ibt FILE]... [--mock-ibt]"
                        .into(),
                );
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if parsed.hours <= 0.0 {
        return Err("--hours must be above 0".into());
    }
    Ok(parsed)
}

fn number(text: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{text} is not a number"))
}

/// One widget in the soak, presented at its own update rate like the HUD.
struct Slot {
    widget: HeadlessWidget,
    every: u64,
}

/// Every widget kind: the Broadcast preset's instances with their settings,
/// plus one default instance of each kind the preset leaves out.
fn widgets(profile: &Profile) -> Vec<Slot> {
    let mut slots: Vec<Slot> = profile
        .widgets
        .iter()
        .map(|instance| {
            let mut widget = HeadlessWidget::new(instance.kind);
            widget.set_settings(&instance.settings);
            let hz = instance.update_hz.unwrap_or(default_hz(instance.kind));
            Slot {
                widget,
                every: every(hz),
            }
        })
        .collect();
    for kind in WidgetKind::ALL {
        if !slots.iter().any(|slot| slot.widget.kind() == kind) {
            slots.push(Slot {
                widget: HeadlessWidget::new(kind),
                every: every(default_hz(kind)),
            });
        }
    }
    slots
}

/// Ticks between presentations at `hz`.
fn every(hz: u32) -> u64 {
    (TICK_HZ / u64::from(hz.max(1))).max(1)
}

/// Heap growth between the window after warm-up and the last window, as a
/// fraction. Each window takes its peak, so the saw-tooth of a session
/// restart is not read as growth. `None` when there are too few samples.
fn growth(samples: &[usize]) -> Option<(usize, usize, f64)> {
    let window = (samples.len() / 10).max(1);
    // The first window is warm-up: track paths, histories and caches fill.
    if samples.len() < window * 3 {
        return None;
    }
    let peak = |s: &[usize]| s.iter().copied().max().unwrap_or(0);
    let baseline = peak(&samples[window..window * 2]);
    let end = peak(&samples[samples.len() - window..]);
    if baseline == 0 {
        return None;
    }
    #[expect(clippy::cast_precision_loss, reason = "byte counts far below 2^52")]
    let ratio = end as f64 / baseline as f64 - 1.0;
    Some((baseline, end, ratio))
}

#[derive(Debug, Default)]
struct Totals {
    frames: u64,
    presents: u64,
    changed: u64,
    failures: u64,
    sessions: u64,
    samples: Vec<usize>,
}

fn source_for(args: &Args, run: usize) -> Result<(Box<dyn TelemetrySource>, Connection), String> {
    if args.ibt.is_empty() {
        let seed = args.seed.wrapping_add(run as u64);
        return Ok((Box::new(MockSource::new(seed)), Connection::Preview));
    }
    let path = &args.ibt[run % args.ibt.len()];
    let mut source = open_replay(path).map_err(|err| err.to_string())?;
    source
        .control(ReplayCommand::Speed(8.0))
        .map_err(|err| err.to_string())?;
    Ok((Box::new(source), Connection::Replay))
}

async fn soak(args: &Args) -> Result<Totals, String> {
    let profile = Profile::broadcast(&MonitorKey::new("soak", 2560, 1440));
    let (library, _) = DduLibrary::from_tables(&profile.ddus);
    let env =
        PresentEnv::new(model_units(&Units::default())).with_ddus(std::sync::Arc::new(library));
    let mut slots = widgets(&profile);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "hours > 0, checked"
    )]
    let target = (args.hours * 3600.0 * TICK_HZ as f64) as u64;

    let mut totals = Totals::default();
    let mut engine = DerivationEngine::default();
    let mut run = 0;
    while totals.frames < target {
        let (mut source, connection) = source_for(args, run)?;
        run += 1;
        engine.reset_history();
        loop {
            if totals.frames >= target {
                break;
            }
            let event = source.next_event().await.map_err(|err| err.to_string())?;
            match event {
                Some(SourceEvent::Session(update)) => {
                    totals.sessions += 1;
                    engine.set_session(update.info, Some(update.raw));
                }
                Some(SourceEvent::Frame(frame)) => {
                    let snapshot = engine.process(&frame, connection);
                    totals.frames += 1;
                    for slot in &mut slots {
                        if totals.frames % slot.every != 0 {
                            continue;
                        }
                        totals.presents += 1;
                        match slot.widget.present(&snapshot, &env) {
                            Ok(true) => totals.changed += 1,
                            Ok(false) => {}
                            Err(message) => {
                                totals.failures += 1;
                                eprintln!(
                                    "widget {:?} panicked at frame {}: {message}",
                                    slot.widget.kind(),
                                    totals.frames
                                );
                            }
                        }
                    }
                    if totals.frames % SAMPLE_EVERY == 0 {
                        totals.samples.push(LIVE.load(Ordering::Relaxed));
                    }
                    if totals.frames % (SAMPLE_EVERY * 60) == 0 {
                        println!(
                            "{:>5.1} h  heap {:>8} KiB  presents {}",
                            totals.frames as f64 / (TICK_HZ * 3600) as f64,
                            LIVE.load(Ordering::Relaxed) / 1024,
                            totals.presents
                        );
                    }
                }
                Some(SourceEvent::Discontinuity) => engine.reset_history(),
                // Loop: the next file (or the next mock seed) starts fresh.
                Some(SourceEvent::EndOfReplay) | None => break,
            }
        }
    }
    Ok(totals)
}

/// Seconds of the mock race `--mock-ibt` records (about 56 MB at 60 Hz).
const MOCK_IBT_SECONDS: f64 = 300.0;

/// Writes the mock race as an `.ibt` file. The file is deleted on drop.
fn write_mock_ibt(seed: u64) -> Result<TempFile, String> {
    let (builder, _) = record_mock_race(seed, MOCK_IBT_SECONDS);
    TempFile::with_bytes("soak-mock-race", &builder.build())
        .map_err(|err| format!("cannot write the mock .ibt: {err}"))
}

fn main() -> ExitCode {
    let mut args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let _mock_file = if args.mock_ibt {
        match write_mock_ibt(args.seed) {
            Ok(file) => {
                args.ibt.push(file.path().to_path_buf());
                Some(file)
            }
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("cannot start the runtime: {err}");
            return ExitCode::from(2);
        }
    };
    let started = std::time::Instant::now();
    let totals = match runtime.block_on(soak(&args)) {
        Ok(totals) => totals,
        Err(message) => {
            eprintln!("soak stopped: {message}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "simulated {:.1} h in {:.0?}: {} frames, {} sessions, {} presents ({} changed), {} widget failures",
        totals.frames as f64 / (TICK_HZ * 3600) as f64,
        started.elapsed(),
        totals.frames,
        totals.sessions,
        totals.presents,
        totals.changed,
        totals.failures
    );
    let mut ok = totals.failures == 0;
    match growth(&totals.samples) {
        Some((baseline, end, ratio)) => {
            println!(
                "heap after warm-up {} KiB, at the end {} KiB: {:+.1}% (limit {:+.1}%)",
                baseline / 1024,
                end / 1024,
                ratio * 100.0,
                args.max_growth * 100.0
            );
            ok &= ratio <= args.max_growth;
        }
        None => println!("run too short to measure heap growth"),
    }
    if ok {
        println!("soak passed");
        ExitCode::SUCCESS
    } else {
        println!("soak failed");
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn parses_flags() {
        let parsed = args(&["--hours", "0.5", "--ibt", "a.ibt", "--max-growth", "0.2"]);
        let parsed = parsed.unwrap_or_else(|err| unreachable!("{err}"));
        assert!((parsed.hours - 0.5).abs() < f64::EPSILON);
        assert_eq!(parsed.ibt, vec![PathBuf::from("a.ibt")]);
        assert!((parsed.max_growth - 0.2).abs() < f64::EPSILON);
        assert!(args(&["--hours", "0"]).is_err());
        assert!(args(&["--hours"]).is_err());
        assert!(args(&["--what"]).is_err());
    }

    #[test]
    fn growth_compares_peaks_after_warm_up() {
        // Warm-up spike, then a flat saw-tooth: no growth.
        let mut flat = vec![900; 10];
        flat.extend((0..90).map(|i| if i % 5 == 0 { 120 } else { 100 }));
        let (baseline, end, ratio) = growth(&flat).unwrap_or_default();
        assert_eq!((baseline, end), (120, 120));
        assert!(ratio.abs() < 1e-9);

        // A steady leak shows.
        let leak: Vec<usize> = (0..100).map(|i| 100 + i).collect();
        let (_, _, ratio) = growth(&leak).unwrap_or_default();
        assert!(ratio > 0.5);

        assert!(growth(&[1, 2]).is_none());
    }

    #[test]
    fn every_widget_kind_is_soaked() {
        let profile = Profile::broadcast(&MonitorKey::new("soak", 2560, 1440));
        let slots = widgets(&profile);
        for kind in WidgetKind::ALL {
            assert!(
                slots.iter().any(|slot| slot.widget.kind() == kind),
                "{kind:?}"
            );
        }
        assert_eq!(every(60), 1);
        assert_eq!(every(10), 6);
        assert_eq!(every(0), 60);
    }

    #[test]
    fn a_short_mock_soak_runs_clean() {
        let args = Args {
            hours: 0.05,
            seed: 3,
            max_growth: 0.10,
            ibt: Vec::new(),
            mock_ibt: false,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build();
        let runtime = runtime.unwrap_or_else(|err| unreachable!("{err}"));
        let totals = runtime
            .block_on(soak(&args))
            .unwrap_or_else(|err| unreachable!("{err}"));
        assert_eq!(totals.frames, 10_800);
        assert_eq!(totals.failures, 0);
        assert!(totals.changed > 0);
        assert_eq!(totals.samples.len(), 3);
    }
}
