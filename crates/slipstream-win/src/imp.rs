//! Win32 implementation. Every `unsafe` block calls a documented Win32 API
//! with handles we own or that the OS just gave us.

use std::path::Path;

use windows::Win32::Foundation::{
    COLORREF, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, RECT,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW,
    RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForSystem, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST, IsWindow,
    LWA_ALPHA, MONITORINFOF_PRIMARY, SM_CXSMICON, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{BOOL, HSTRING, PCWSTR};

use crate::{InputMode, MonitorInfo, NativeWindow, WinError};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Slipstream";

fn hwnd(window: NativeWindow) -> HWND {
    HWND(window.raw() as *mut core::ffi::c_void)
}

fn call_err(what: &str, e: windows::core::Error) -> WinError {
    WinError::Call(format!("{what}: {e}"))
}

/// Applies the overlay extended styles for `mode`.
pub fn apply_overlay_style(window: NativeWindow, mode: InputMode) -> Result<(), WinError> {
    let hwnd = hwnd(window);
    // SAFETY: `hwnd` is a live top-level window owned by this process.
    let current = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let always = WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0;
    let locked = WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0;
    let next = match mode {
        InputMode::Locked => current | always | locked,
        InputMode::Interactive => (current | always) & !locked,
    };
    if next != current {
        // SAFETY: as above; GWL_EXSTYLE takes a style bitmask.
        unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next as isize) };
    }
    // A layered window draws nothing until its attributes are set. Full
    // opacity keeps GPUI's per-pixel alpha (DirectComposition) intact.
    // SAFETY: as above.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) }
        .map_err(|e| call_err("SetLayeredWindowAttributes", e))?;
    // SAFETY: as above; the flags keep position, size and activation.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    }
    .map_err(|e| call_err("SetWindowPos", e))
}

/// The window that has the foreground now, if any.
pub fn foreground_window() -> Option<NativeWindow> {
    // SAFETY: no arguments; returns a window handle or null.
    let handle = unsafe { GetForegroundWindow() };
    (!handle.is_invalid()).then_some(NativeWindow(handle.0 as isize))
}

/// Gives the foreground back to `window` after an overlay took it (edit mode
/// activates the canvas for keyboard nudges). Locked styles stop future
/// activation but do not deactivate a window that is already active. Does
/// nothing if `window` no longer exists.
pub fn restore_foreground(window: NativeWindow) -> Result<(), WinError> {
    let handle = hwnd(window);
    // SAFETY: IsWindow accepts any value; SetForegroundWindow gets a handle
    // IsWindow just confirmed.
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return Ok(());
        }
        if SetForegroundWindow(handle).as_bool() {
            Ok(())
        } else {
            Err(WinError::Call("SetForegroundWindow was refused".to_owned()))
        }
    }
}

/// Puts the window back on top: call on foreground changes, Alt-Tab or
/// resolution changes (risk R5).
pub fn reassert_topmost(window: NativeWindow) -> Result<(), WinError> {
    // SAFETY: live window handle; no move, size or activation.
    unsafe {
        SetWindowPos(
            hwnd(window),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
    .map_err(|e| call_err("SetWindowPos", e))
}

/// Makes the canvas a borderless popup exactly covering its monitor. GPUI's
/// popup windows keep invisible frame borders that would take clicks a few
/// pixels into a neighbouring monitor in edit mode.
pub fn fit_to_monitor(window: NativeWindow) -> Result<(), WinError> {
    let hwnd = hwnd(window);
    // SAFETY: `hwnd` is a live top-level window owned by this process.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let frame = WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
    let next = (style & !frame) | WS_POPUP.0;
    if next != style {
        // SAFETY: as above; GWL_STYLE takes a style bitmask.
        unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, next as isize) };
    }
    // SAFETY: as above; the monitor handle comes from the OS.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    // SAFETY: `info` is a correctly sized MONITORINFO.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return Err(WinError::Call("GetMonitorInfoW failed".into()));
    }
    let r = info.rcMonitor;
    // SAFETY: live window; no activation.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    }
    .map_err(|e| call_err("SetWindowPos", e))
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<MonitorInfo>` passed by `monitors`,
    // alive for the duration of EnumDisplayMonitors.
    let out = unsafe { &mut *(data.0 as *mut Vec<MonitorInfo>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a correctly sized MONITORINFOEXW.
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut MONITORINFO) };
    if ok.as_bool() {
        let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
        // SAFETY: valid monitor handle and out-pointers.
        let scale =
            match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
                Ok(()) => dpi_x as f32 / 96.0,
                Err(_) => 1.0,
            };
        let r = info.monitorInfo.rcMonitor;
        let len = info
            .szDevice
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(info.szDevice.len());
        out.push(MonitorInfo {
            device_id: String::from_utf16_lossy(&info.szDevice[..len]),
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
            scale: scale.max(1.0),
            is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    BOOL(1)
}

/// Every monitor, primary first.
pub fn monitors() -> Vec<MonitorInfo> {
    let mut out: Vec<MonitorInfo> = Vec::new();
    // SAFETY: the callback only runs during this call and receives a pointer
    // to `out`, which outlives it.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&mut out as *mut _ as isize),
        );
    }
    out.sort_by_key(|m| !m.is_primary);
    out
}

/// Side of the shell's small icons, such as the tray icon, in pixels at the
/// system DPI: 16 at 100 % scaling, 24 at 150 %.
pub fn small_icon_size() -> u32 {
    // SAFETY: neither call takes pointers; both only read system settings.
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
    u32::try_from(size).ok().filter(|&s| s > 0).unwrap_or(16)
}

/// True while an app runs in exclusive full screen (D3D), where no overlay
/// can show (PLAT-05).
pub fn exclusive_fullscreen_active() -> bool {
    // SAFETY: no arguments; returns a state enum.
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// A named mutex held for the life of the process (PLAT-32).
#[derive(Debug)]
pub struct SingleInstance(HANDLE);

// SAFETY: a mutex handle may be closed from any thread.
unsafe impl Send for SingleInstance {}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: we own the handle; closing it releases the instance.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// `Ok(None)` when another instance already holds `name`.
pub fn acquire_single_instance(name: &str) -> Result<Option<SingleInstance>, WinError> {
    let wide = HSTRING::from(format!("Local\\{name}"));
    // SAFETY: default security, not initially owned, a valid name string.
    let handle =
        unsafe { CreateMutexW(None, false, &wide) }.map_err(|e| call_err("CreateMutexW", e))?;
    // SAFETY: reads this thread's last error, set by CreateMutexW.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: we own this handle to the existing mutex.
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Ok(None);
    }
    Ok(Some(SingleInstance(handle)))
}

/// Opt-in autostart with Windows (PLAT-32): a per-user `Run` entry.
pub fn set_autostart(enabled: bool, exe: &Path) -> Result<(), WinError> {
    let key = HSTRING::from(RUN_KEY);
    let value = HSTRING::from(RUN_VALUE);
    let status = if enabled {
        let command: Vec<u16> = format!("\"{}\" --minimised", exe.display())
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: valid key path, value name and a NUL-terminated UTF-16 buffer.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &value,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
        }
    } else {
        // SAFETY: valid key path and value name.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &value) }
    };
    if status.is_ok() || (!enabled && status.0 == 2) {
        Ok(())
    } else {
        Err(WinError::Call(format!(
            "registry update failed: {}",
            status.0
        )))
    }
}

pub fn is_autostart_enabled() -> bool {
    let key = HSTRING::from(RUN_KEY);
    let value = HSTRING::from(RUN_VALUE);
    let mut hkey = HKEY::default();
    // SAFETY: opens the user's Run key for reading into `hkey`.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &key, None, KEY_READ, &mut hkey) }.is_err() {
        return false;
    }
    let mut size = 0u32;
    // SAFETY: size query on an open key.
    let found = unsafe {
        RegGetValueW(
            hkey,
            PCWSTR::null(),
            &value,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    }
    .is_ok();
    // SAFETY: closing the key we opened.
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    found
}
