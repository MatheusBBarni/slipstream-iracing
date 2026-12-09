//! Monitors as Slipstream sees them (PLAT-13): GPUI's displays, keyed by the
//! OS device id and logical size so layouts follow the monitor, not its
//! position.

use gpui_kit::{App, Bounds, DisplayId, Pixels};
use slipstream_config::{LogicalRect, MonitorKey};

/// One monitor that can host a canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub key: MonitorKey,
    pub display: DisplayId,
    /// Logical bounds in GPUI's global coordinates.
    pub bounds: Bounds<Pixels>,
    pub primary: bool,
}

impl Screen {
    /// Logical size, for the layout editor.
    pub fn size(&self) -> (f64, f64) {
        (f64::from(self.key.width), f64::from(self.key.height))
    }

    /// Top-left corner in global logical coordinates.
    pub fn origin(&self) -> (f64, f64) {
        (
            f64::from(f32::from(self.bounds.origin.x)),
            f64::from(f32::from(self.bounds.origin.y)),
        )
    }

    /// The name the interface uses. `number` counts from 1 in [`screens`]
    /// order, so the main screen is "Screen 1 (main)".
    pub fn name(&self, number: usize) -> String {
        if self.primary {
            format!("Screen {number} (main)")
        } else {
            format!("Screen {number}")
        }
    }
}

/// `rect` on `from`, moved to the same relative place on `to` and kept
/// inside it. The size is kept unless `to` is too small for it.
pub fn rect_on_screen(rect: LogicalRect, from: &MonitorKey, to: &MonitorKey) -> LogicalRect {
    let (fw, fh) = (
        f64::from(from.width).max(1.0),
        f64::from(from.height).max(1.0),
    );
    let (tw, th) = (f64::from(to.width), f64::from(to.height));
    // Keep the centre's relative position, so a widget on the right edge of
    // one screen lands on the right edge of the other.
    let cx = (rect.x + rect.width / 2.0) / fw * tw;
    let cy = (rect.y + rect.height / 2.0) / fh * th;
    LogicalRect::new(
        cx - rect.width / 2.0,
        cy - rect.height / 2.0,
        rect.width,
        rect.height,
    )
    .clamped_inside(tw, th)
}

/// Every connected monitor, primary first.
pub fn screens(cx: &App) -> Vec<Screen> {
    let os = slipstream_win::monitors();
    let primary = cx.primary_display().map(|d| d.id());
    let mut out: Vec<Screen> = cx
        .displays()
        .iter()
        .map(|display| {
            let bounds = display.bounds();
            let (x, y) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            // Match the OS monitor by its logical origin.
            let device = os.iter().find(|m| {
                let s = if m.scale > 0.0 { m.scale } else { 1.0 };
                (m.x as f32 / s - x).abs() < 2.0 && (m.y as f32 / s - y).abs() < 2.0
            });
            let device_id = match (device, display.uuid()) {
                (Some(m), _) => m.device_id.clone(),
                (None, Ok(uuid)) => uuid.to_string(),
                (None, Err(_)) => format!("display-{}", u64::from(display.id())),
            };
            let key = MonitorKey::new(
                device_id,
                f32::from(bounds.size.width).round() as u32,
                f32::from(bounds.size.height).round() as u32,
            );
            Screen {
                key,
                display: display.id(),
                bounds,
                primary: Some(display.id()) == primary || device.is_some_and(|m| m.is_primary),
            }
        })
        .collect();
    out.sort_by_key(|s| !s.primary);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_rect_keeps_its_relative_place_and_size() {
        let from = MonitorKey::new("a", 2560, 1440);
        let to = MonitorKey::new("b", 1920, 1080);
        // Top-right corner of a 1440p screen.
        let rect = LogicalRect::new(2560.0 - 420.0, 0.0, 420.0, 300.0);
        let moved = rect_on_screen(rect, &from, &to);
        assert_eq!((moved.width, moved.height), (420.0, 300.0));
        assert!((moved.x + moved.width - 1920.0).abs() < 60.0, "{moved:?}");
        assert!(moved.y < 60.0, "{moved:?}");
    }

    #[test]
    fn moved_rect_stays_inside_a_smaller_screen() {
        let from = MonitorKey::new("a", 3840, 2160);
        let to = MonitorKey::new("b", 1280, 720);
        let rect = LogicalRect::new(3000.0, 1800.0, 1600.0, 900.0);
        let moved = rect_on_screen(rect, &from, &to);
        assert!(moved.x >= 0.0 && moved.y >= 0.0);
        assert!(moved.x + moved.width <= 1280.0 + 1e-9);
        assert!(moved.y + moved.height <= 720.0 + 1e-9);
    }
}
