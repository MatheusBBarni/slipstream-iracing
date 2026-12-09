//! Minidumps for native crashes (PKG-07). Rust panics are reported by the
//! app's panic hook; this covers what a panic hook cannot see, such as an
//! access violation in a driver or in native code.
//!
//! The dump is `MiniDumpNormal`: thread stacks, the module list and the
//! exception, no heap. Stacks can hold fragments of text the app was
//! drawing, so dumps stay on disk until the user reviews and sends them; the
//! app never uploads one by itself (NFR-21, NFR-24).

use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE,
};
use windows::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION, MiniDumpNormal, MiniDumpWriteDump,
    SetUnhandledExceptionFilter,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId,
};
use windows::core::PCWSTR;

use crate::WinError;

/// The dump folder, as UTF-16 without a terminator. Set once.
static DUMP_DIR: OnceLock<Vec<u16>> = OnceLock::new();

/// Continue to the default handler (Windows Error Reporting, then exit).
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

/// Writes a minidump into `dir` when the process crashes. Call once at
/// start; later calls keep the first folder.
pub fn install_crash_dumps(dir: &Path) -> Result<(), WinError> {
    std::fs::create_dir_all(dir).map_err(|e| WinError::Call(e.to_string()))?;
    let wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    let _ = DUMP_DIR.set(wide);
    // SAFETY: `on_crash` has the signature Windows expects and only reads
    // `DUMP_DIR`, which is set before the filter is installed.
    unsafe {
        let _ = SetUnhandledExceptionFilter(Some(on_crash));
    }
    Ok(())
}

/// The file name for a dump: `crash-<ticks>.dmp`, NUL-terminated.
fn dump_path(dir: &[u16], ticks: u64) -> Vec<u16> {
    let name = format!(r"\crash-{ticks}.dmp");
    let mut path = Vec::with_capacity(dir.len() + name.len() + 1);
    path.extend_from_slice(dir);
    path.extend(name.encode_utf16());
    path.push(0);
    path
}

unsafe extern "system" fn on_crash(info: *const EXCEPTION_POINTERS) -> i32 {
    let Some(dir) = DUMP_DIR.get() else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    // SAFETY: plain Win32 calls on the current process. The path buffer is
    // NUL-terminated and outlives the call; the file handle is closed on
    // every path after it was opened.
    unsafe {
        let path = dump_path(dir, GetTickCount64());
        let Ok(file) = CreateFileW(
            PCWSTR(path.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            return EXCEPTION_CONTINUE_SEARCH;
        };
        let exception = MINIDUMP_EXCEPTION_INFORMATION {
            ThreadId: GetCurrentThreadId(),
            ExceptionPointers: info.cast_mut(),
            ClientPointers: false.into(),
        };
        let _ = MiniDumpWriteDump(
            GetCurrentProcess(),
            GetCurrentProcessId(),
            file,
            MiniDumpNormal,
            Some(&raw const exception),
            None,
            None,
        );
        let _ = CloseHandle(file);
    }
    EXCEPTION_CONTINUE_SEARCH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dump_path_is_nul_terminated_inside_the_folder() {
        let dir: Vec<u16> = r"C:\x".encode_utf16().collect();
        let path = dump_path(&dir, 42);
        assert_eq!(path.last(), Some(&0));
        let text = String::from_utf16_lossy(&path[..path.len() - 1]);
        assert_eq!(text, r"C:\x\crash-42.dmp");
    }
}
