//! Pure racing logic for Slipstream. Raw frames and session YAML go in, one
//! immutable [`snapshot::RaceSnapshot`] per frame comes out. No UI, no I/O,
//! no threads: the telemetry crate drives [`engine::DerivationEngine`].

pub mod brand;
pub mod engine;
pub mod flags;
pub mod format;
pub mod fuel;
pub mod input;
pub mod lap;
pub mod relative;
pub mod session;
pub mod snapshot;
pub mod standings;
pub mod track_map;

pub use engine::{DerivationEngine, EngineSettings};
pub use snapshot::RaceSnapshot;
