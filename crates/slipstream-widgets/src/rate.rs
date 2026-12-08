//! Per-widget decimation (PRD "Update rates per consumer").
//!
//! The telemetry thread publishes snapshots at up to 60 Hz. Each widget
//! derives its presentation at most at its own rate, and immediately when an
//! event it must not miss happens: a lap crossing (Standings, fuel), a roster
//! change, or a change of connection. The widget is then notified only if its
//! presentation actually changed.

use std::time::{Duration, Instant};

use slipstream_model::RaceSnapshot;
use slipstream_model::snapshot::Connection;

/// Default rates in Hz, from the PRD table.
pub mod hz {
    /// Input trace, tachometer, radar bars, DDU gear and RPM.
    pub const REALTIME: u32 = 60;
    /// Track map.
    pub const TRACK_MAP: u32 = 30;
    /// Relative.
    pub const RELATIVE: u32 = 20;
    /// DDU value tiles.
    pub const VALUE: u32 = 10;
    /// Standings (plus every lap crossing).
    pub const STANDINGS: u32 = 4;
    /// Fuel display (the model itself updates on lap crossings).
    pub const FUEL: u32 = 2;
    /// Session header, weather.
    pub const SLOW: u32 = 1;
}

/// Decides whether a widget re-derives its presentation for a snapshot.
#[derive(Debug, Clone)]
pub struct UpdateGate {
    interval: Duration,
    last: Option<Instant>,
    lap_crossings: u64,
    roster_revision: u64,
    connection: Connection,
}

impl UpdateGate {
    /// A gate at `hz` (clamped to `1..=60`).
    #[must_use]
    pub fn new(hz: u32) -> Self {
        Self {
            interval: interval(hz),
            last: None,
            lap_crossings: 0,
            roster_revision: 0,
            connection: Connection::Waiting,
        }
    }

    /// Changes the rate.
    pub fn set_hz(&mut self, hz: u32) {
        self.interval = interval(hz);
    }

    /// Forces the next snapshot through (settings or theme changed).
    pub fn invalidate(&mut self) {
        self.last = None;
    }

    /// True when the widget should present `snapshot` now.
    pub fn should_update(&mut self, now: Instant, snapshot: &RaceSnapshot) -> bool {
        let event = snapshot.lap_crossings != self.lap_crossings
            || snapshot.roster_revision != self.roster_revision
            || snapshot.connection != self.connection;
        // A small tolerance keeps a 60 Hz widget from skipping every other
        // frame when frames arrive a fraction early.
        let due = self.last.is_none_or(|last| {
            now.saturating_duration_since(last) + (self.interval / 8).min(JITTER) >= self.interval
        });
        if event || due {
            self.last = Some(now);
            self.lap_crossings = snapshot.lap_crossings;
            self.roster_revision = snapshot.roster_revision;
            self.connection = snapshot.connection;
            true
        } else {
            false
        }
    }
}

/// Largest early arrival still treated as on time.
const JITTER: Duration = Duration::from_millis(4);

fn interval(hz: u32) -> Duration {
    Duration::from_secs(1) / hz.clamp(1, 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimates_to_the_rate() {
        let mut gate = UpdateGate::new(4);
        let snapshot = RaceSnapshot::default();
        let start = Instant::now();
        let passed = (0..60)
            .filter(|frame| {
                gate.should_update(start + Duration::from_millis(frame * 1000 / 60), &snapshot)
            })
            .count();
        assert_eq!(passed, 4);
    }

    #[test]
    fn realtime_rate_passes_every_frame() {
        let mut gate = UpdateGate::new(60);
        let snapshot = RaceSnapshot::default();
        let start = Instant::now();
        let passed = (0..60)
            .filter(|frame| {
                gate.should_update(start + Duration::from_micros(frame * 16_600), &snapshot)
            })
            .count();
        assert_eq!(passed, 60);
    }

    #[test]
    fn lap_crossings_bypass_the_rate() {
        let mut gate = UpdateGate::new(1);
        let mut snapshot = RaceSnapshot::default();
        let now = Instant::now();
        assert!(gate.should_update(now, &snapshot));
        assert!(!gate.should_update(now, &snapshot));
        snapshot.lap_crossings = 1;
        assert!(gate.should_update(now, &snapshot));
    }
}
