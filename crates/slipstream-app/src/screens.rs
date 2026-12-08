//! Monitors as Slipstream sees them (PLAT-13): GPUI's displays, keyed by the
//! OS device id and logical size so layouts follow the monitor, not its
//! position.

use gpui_kit::{App, Bounds, DisplayId, Pixels};
use slipstream_config::MonitorKey;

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
