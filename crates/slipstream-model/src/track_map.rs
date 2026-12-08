//! Track paths for the track map (W10).
//!
//! Slipstream ships no sim-exported track maps. It records the outline from
//! the player's own first clean lap by integrating `VelocityX/Y` and `Yaw`,
//! then resamples it uniformly by lap distance, closes the loop, and
//! normalises it to a unit box. Paths are cached per `TrackID` by the app.

use crate::relative::wrap_lap_fraction;

/// Samples per recorded path.
pub const PATH_SAMPLES: usize = 400;

/// A closed track outline, `PATH_SAMPLES` points evenly spaced by lap
/// distance, normalised so the longer side spans 0..1.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TrackPath {
    pub track_id: i32,
    pub points: Vec<[f32; 2]>,
    /// Width / height of the outline's bounding box.
    pub aspect: f32,
}

impl TrackPath {
    /// Point at a lap fraction, interpolated.
    pub fn point_at(&self, pct: f32) -> [f32; 2] {
        let n = self.points.len();
        if n == 0 {
            return [0.5, 0.5];
        }
        let x = pct.rem_euclid(1.0) * n as f32;
        let i = (x.floor() as usize) % n;
        let j = (i + 1) % n;
        let t = x - x.floor();
        let (a, b) = (self.points[i], self.points[j]);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    /// Builds a path from raw `(pct, x, y)` samples covering one lap.
    pub fn from_samples(track_id: i32, samples: &[(f32, f32, f32)]) -> Option<Self> {
        if samples.len() < 32 {
            return None;
        }
        let mut sorted: Vec<(f32, f32, f32)> = samples
            .iter()
            .copied()
            .filter(|(p, x, y)| p.is_finite() && x.is_finite() && y.is_finite())
            .collect();
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
        sorted.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
        let coverage = sorted.last()?.0 - sorted.first()?.0;
        if coverage < 0.95 {
            return None;
        }

        // Resample uniformly by pct.
        let mut points = Vec::with_capacity(PATH_SAMPLES);
        let mut k = 0;
        for s in 0..PATH_SAMPLES {
            let pct = s as f32 / PATH_SAMPLES as f32;
            while k + 1 < sorted.len() && sorted[k + 1].0 < pct {
                k += 1;
            }
            let a = sorted[k];
            let b = sorted.get(k + 1).copied().unwrap_or(a);
            let t = if b.0 > a.0 {
                ((pct - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            points.push([a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t]);
        }

        // Close the loop: spread the gap between the last point and the
        // extrapolated start linearly over the lap.
        let first = points[0];
        let last = points[PATH_SAMPLES - 1];
        let prev = points[PATH_SAMPLES - 2];
        let expected = [2.0 * last[0] - prev[0], 2.0 * last[1] - prev[1]];
        let error = [expected[0] - first[0], expected[1] - first[1]];
        for (s, p) in points.iter_mut().enumerate() {
            let w = s as f32 / PATH_SAMPLES as f32;
            p[0] -= error[0] * w;
            p[1] -= error[1] * w;
        }

        // Normalise to a unit box.
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in &points {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        let (w, h) = (max_x - min_x, max_y - min_y);
        let span = w.max(h);
        if span.is_nan() || span <= 1.0 {
            return None;
        }
        for p in &mut points {
            p[0] = (p[0] - min_x) / span;
            // Screen coordinates: y grows downwards.
            p[1] = 1.0 - (p[1] - min_y) / span - (1.0 - h / span);
        }
        Some(Self {
            track_id,
            points,
            aspect: if h > 0.0 { w / h } else { 1.0 },
        })
    }
}

/// Per-frame input to the recorder.
#[derive(Debug, Clone, Copy, Default)]
pub struct RecorderInput {
    pub session_time: f64,
    pub lap_completed: i32,
    pub lap_dist_pct: f32,
    pub velocity_x: Option<f32>,
    pub velocity_y: Option<f32>,
    pub yaw: Option<f32>,
    /// On pit road, off track, towed or replay-seeked: the lap is unusable.
    pub disturbed: bool,
}

/// Records the player's first clean lap into a [`TrackPath`].
#[derive(Debug, Clone, Default)]
pub struct TrackRecorder {
    track_id: i32,
    recording_lap: Option<i32>,
    position: (f32, f32),
    last_time: Option<f64>,
    last_pct: Option<f32>,
    samples: Vec<(f32, f32, f32)>,
    clean: bool,
}

impl TrackRecorder {
    pub fn new(track_id: i32) -> Self {
        Self {
            track_id,
            ..Self::default()
        }
    }

    pub fn track_id(&self) -> i32 {
        self.track_id
    }

    /// Lap fraction recorded so far, while recording.
    pub fn progress(&self) -> Option<f32> {
        self.recording_lap.map(|_| self.last_pct.unwrap_or(0.0))
    }

    /// Feeds one frame; returns a path when a clean lap completes.
    pub fn update(&mut self, input: &RecorderInput) -> Option<TrackPath> {
        let (Some(vx), Some(vy), Some(yaw)) = (input.velocity_x, input.velocity_y, input.yaw)
        else {
            return None;
        };
        let jumped = self
            .last_pct
            .is_some_and(|p| wrap_lap_fraction(input.lap_dist_pct - p).abs() > 0.05);
        let dt = match self.last_time {
            Some(t) if input.session_time > t && input.session_time - t < 0.5 => {
                (input.session_time - t) as f32
            }
            Some(_) => {
                self.clean = false;
                0.0
            }
            None => 0.0,
        };
        self.last_time = Some(input.session_time);
        self.last_pct = Some(input.lap_dist_pct);
        if input.disturbed || jumped {
            self.clean = false;
        }

        let mut finished = None;
        match self.recording_lap {
            Some(lap) if input.lap_completed == lap + 1 => {
                if self.clean {
                    finished = TrackPath::from_samples(self.track_id, &self.samples);
                }
                self.begin(input.lap_completed, input.disturbed);
            }
            Some(lap) if input.lap_completed != lap => {
                self.begin(input.lap_completed, input.disturbed)
            }
            Some(_) => {
                let (s, c) = yaw.sin_cos();
                self.position.0 += (vx * c - vy * s) * dt;
                self.position.1 += (vx * s + vy * c) * dt;
                if self.samples.len() < 20_000 {
                    self.samples
                        .push((input.lap_dist_pct, self.position.0, self.position.1));
                }
            }
            None => self.begin(input.lap_completed, true),
        }
        finished
    }

    fn begin(&mut self, lap: i32, disturbed: bool) {
        self.recording_lap = Some(lap);
        self.position = (0.0, 0.0);
        self.samples.clear();
        // The lap the recorder first sees is joined mid-way: never clean.
        self.clean = !disturbed && self.last_time.is_some();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drives a circle of radius 100 m at 20 m/s and checks the recorded
    /// path is a closed, normalised circle.
    #[test]
    fn records_a_circle() {
        let mut rec = TrackRecorder::new(1);
        let r = 100.0f32;
        let v = 20.0f32;
        let lap_time = 2.0 * std::f32::consts::PI * r / v;
        let dt = 1.0 / 60.0;
        let mut path = None;
        let mut t = 0.0f64;
        // Start mid-lap so the first partial lap is discarded.
        let mut dist = 0.5f32;
        while t < f64::from(lap_time) * 3.0 && path.is_none() {
            let lap = dist.floor() as i32;
            let pct = dist - dist.floor();
            let yaw = pct * 2.0 * std::f32::consts::PI + std::f32::consts::FRAC_PI_2;
            path = rec.update(&RecorderInput {
                session_time: t,
                lap_completed: lap,
                lap_dist_pct: pct,
                velocity_x: Some(v),
                velocity_y: Some(0.0),
                yaw: Some(yaw),
                disturbed: false,
            });
            t += f64::from(dt);
            dist += dt / lap_time;
        }
        let path = path.expect("a clean lap was recorded");
        assert_eq!(path.points.len(), PATH_SAMPLES);
        assert!((path.aspect - 1.0).abs() < 0.05, "aspect {}", path.aspect);
        let a = path.point_at(0.0);
        let b = path.point_at(0.5);
        let diameter = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        assert!((diameter - 1.0).abs() < 0.05, "diameter {diameter}");
        let end = path.point_at(0.9999);
        assert!(((end[0] - a[0]).powi(2) + (end[1] - a[1]).powi(2)).sqrt() < 0.02);
    }

    #[test]
    fn disturbed_lap_is_not_recorded() {
        let mut rec = TrackRecorder::new(1);
        let mut out = None;
        for frame in 0..2000 {
            let dist = frame as f32 / 600.0;
            out = out.or(rec.update(&RecorderInput {
                session_time: f64::from(frame) / 60.0,
                lap_completed: dist.floor() as i32,
                lap_dist_pct: dist.fract(),
                velocity_x: Some(30.0),
                velocity_y: Some(0.0),
                yaw: Some(dist * std::f32::consts::TAU),
                disturbed: true,
            }));
        }
        assert!(out.is_none());
    }

    #[test]
    fn too_few_samples() {
        assert!(TrackPath::from_samples(1, &[(0.0, 0.0, 0.0)]).is_none());
    }
}
