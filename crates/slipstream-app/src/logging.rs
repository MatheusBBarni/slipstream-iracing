//! Logging (`tracing` with a daily rolling file, 7 files kept).
//!
//! Logs never contain driver names or customer ids (NFR-24): the model and
//! telemetry crates log car indexes and counts only.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, fmt};

/// Installs the global subscriber. Keep the guard alive for the whole run so
/// buffered lines are flushed on exit.
pub fn init(logs: Option<&Path>) -> Option<WorkerGuard> {
    let filter =
        EnvFilter::try_from_env("SLIPSTREAM_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let stderr = fmt::layer().with_writer(std::io::stderr);
    let file = logs.and_then(|dir| {
        Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix("slipstream")
            .filename_suffix("log")
            .max_log_files(7)
            .build(dir)
            .ok()
    });
    match file {
        Some(appender) => {
            let (writer, guard) = tracing_appender::non_blocking(appender);
            tracing_subscriber::registry()
                .with(filter)
                .with(stderr)
                .with(fmt::layer().with_ansi(false).with_writer(writer))
                .init();
            Some(guard)
        }
        None => {
            tracing_subscriber::registry()
                .with(filter)
                .with(stderr)
                .init();
            None
        }
    }
}
