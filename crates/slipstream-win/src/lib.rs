//! Win32 overlay behaviour for Slipstream canvas windows (PRD "Overlay window
//! behaviour"), plus monitor/DPI enumeration, single-instance, autostart and
//! the exclusive-full-screen check.
//!
//! GPUI creates the window; this crate takes its native `HWND` and applies
//! extended styles:
//!
//! - `WS_EX_TOPMOST`: stays above the borderless sim window (PLAT-10).
//! - `WS_EX_LAYERED | WS_EX_TRANSPARENT`: click-through while the layout is
//!   locked (PLAT-11); removed in edit mode (PLAT-12).
//! - `WS_EX_NOACTIVATE`: never becomes the foreground window while locked
//!   (PLAT-14).
//! - `WS_EX_TOOLWINDOW`: no taskbar or Alt-Tab entry.
//!
//! M0 spike 1 findings (gpui-kit 0.13 / gpui-pre 0.3.16): `gpui::Window`
//! implements `HasWindowHandle`, so the `HWND` is reachable; GPUI's Windows
//! backend sets `GWL_EXSTYLE` only at creation, so these styles survive its
//! later window updates; GPUI answers `WM_MOUSEACTIVATE` with `MA_ACTIVATE`,
//! so focus is protected by click-through, not by `WS_EX_NOACTIVATE` alone.
//!
//! On other OSes every function is a no-op or returns
//! [`WinError::Unsupported`]: the rest of the app runs in replay mode there.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};

#[derive(Debug, thiserror::Error)]
pub enum WinError {
    #[error("this needs Windows")]
    Unsupported,
    #[error("the window has no Win32 handle")]
    NoHandle,
    #[error("Win32 call failed: {0}")]
    Call(String),
}

/// A native top-level window handle (`HWND` as an integer, so it is `Send`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NativeWindow(isize);

impl NativeWindow {
    /// Reads the `HWND` of a window that implements `HasWindowHandle`
    /// (GPUI's `Window` does).
    pub fn from_handle(window: &impl HasWindowHandle) -> Result<Self, WinError> {
        let handle = window.window_handle().map_err(|_| WinError::NoHandle)?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Ok(Self(h.hwnd.get())),
            _ => Err(WinError::NoHandle),
        }
    }

    pub fn raw(self) -> isize {
        self.0
    }
}

/// Whether a canvas lets input through to the sim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    /// Locked: click-through, never activates (PLAT-11, PLAT-14).
    Locked,
    /// Edit mode: the canvas takes mouse and keyboard input (PLAT-12).
    Interactive,
}

/// A monitor, in physical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorInfo {
    /// GDI device name, e.g. `\\.\DISPLAY1`.
    pub device_id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// DPI scale factor (1.0 = 100%).
    pub scale: f32,
    pub is_primary: bool,
}

impl MonitorInfo {
    /// Size in logical pixels.
    pub fn logical_size(&self) -> (f32, f32) {
        let s = if self.scale > 0.0 { self.scale } else { 1.0 };
        (self.width as f32 / s, self.height as f32 / s)
    }
}

#[cfg(windows)]
mod crash;
#[cfg(windows)]
mod imp;

#[cfg(windows)]
pub use crash::install_crash_dumps;

#[cfg(windows)]
pub use imp::{
    SingleInstance, acquire_single_instance, apply_overlay_style, exclusive_fullscreen_active,
    fit_to_monitor, foreground_window, is_autostart_enabled, monitors, reassert_topmost,
    restore_foreground, set_autostart, small_icon_size,
};

#[cfg(not(windows))]
mod fallback {
    use super::{InputMode, MonitorInfo, NativeWindow, WinError};

    pub fn apply_overlay_style(_: NativeWindow, _: InputMode) -> Result<(), WinError> {
        Err(WinError::Unsupported)
    }

    pub fn reassert_topmost(_: NativeWindow) -> Result<(), WinError> {
        Err(WinError::Unsupported)
    }

    pub fn fit_to_monitor(_: NativeWindow) -> Result<(), WinError> {
        Err(WinError::Unsupported)
    }

    pub fn monitors() -> Vec<MonitorInfo> {
        Vec::new()
    }

    pub fn exclusive_fullscreen_active() -> bool {
        false
    }

    /// A tray size that reads well on macOS menu bars and Linux panels.
    pub fn small_icon_size() -> u32 {
        32
    }

    pub fn foreground_window() -> Option<NativeWindow> {
        None
    }

    pub fn restore_foreground(_: NativeWindow) -> Result<(), WinError> {
        Err(WinError::Unsupported)
    }

    /// Held for the life of the process.
    #[derive(Debug)]
    pub struct SingleInstance;

    /// Always succeeds off Windows (development builds).
    pub fn acquire_single_instance(_: &str) -> Result<Option<SingleInstance>, WinError> {
        Ok(Some(SingleInstance))
    }

    pub fn set_autostart(_: bool, _: &std::path::Path) -> Result<(), WinError> {
        Err(WinError::Unsupported)
    }

    pub fn is_autostart_enabled() -> bool {
        false
    }

    /// Native crash dumps are Windows-only; elsewhere panics are still reported.
    pub fn install_crash_dumps(_: &std::path::Path) -> Result<(), WinError> {
        Err(WinError::Unsupported)
    }
}

#[cfg(not(windows))]
pub use fallback::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_size_divides_by_scale() {
        let m = MonitorInfo {
            device_id: "x".into(),
            x: 0,
            y: 0,
            width: 3840,
            height: 2160,
            scale: 1.5,
            is_primary: true,
        };
        assert_eq!(m.logical_size(), (2560.0, 1440.0));
    }

    #[cfg(windows)]
    #[test]
    fn enumerates_at_least_one_monitor_with_a_primary() {
        let all = monitors();
        // CI runners may be headless; only check consistency when present.
        if !all.is_empty() {
            assert_eq!(all.iter().filter(|m| m.is_primary).count(), 1);
            assert!(
                all.iter()
                    .all(|m| m.width > 0 && m.height > 0 && m.scale >= 1.0)
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn single_instance_is_exclusive() {
        let name = format!("SlipstreamTest-{}", std::process::id());
        let first = acquire_single_instance(&name).unwrap();
        assert!(first.is_some());
        assert!(acquire_single_instance(&name).unwrap().is_none());
        drop(first);
        assert!(acquire_single_instance(&name).unwrap().is_some());
    }
}
