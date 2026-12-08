//! Telemetry for Slipstream: the [`TelemetrySource`] trait, the pitwall live
//! and `.ibt` adapters, the kerb fallback adapter, the mock simulator and the
//! telemetry thread that turns frames into `Arc<RaceSnapshot>`.
//!
//! This is the only crate that may import `pitwall` or `kerb` (CLAUDE.md).

pub mod mock;
pub mod service;
pub mod source;

// Adapters (pitwall live and replay, kerb fallback) and their shared decoding.
pub mod decode;
pub mod ibt;
#[cfg(all(feature = "kerb", windows))]
pub mod kerb_adapter;
pub mod live;
pub mod replay;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use decode::{FrameDecoder, VarLayout};
#[cfg(all(feature = "kerb", windows))]
pub use kerb_adapter::{KerbSource, connect as connect_kerb};
pub use live::{LiveSource, connect as connect_live};
pub use replay::{ReplaySource, open as open_replay};

pub use service::{ServiceCommand, ServiceOptions, ServiceStatus, TelemetryService};
pub use source::{
    ReplayCommand, ReplayPosition, SessionUpdate, SourceEvent, SourceKind, SourceRequest,
    TelemetryError, TelemetrySource,
};
