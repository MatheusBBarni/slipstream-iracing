//! Where Slipstream keeps its files: `%APPDATA%\Slipstream` on Windows, the
//! platform config directory elsewhere, or next to the exe in a portable
//! copy (PKG-05).

use std::path::{Path, PathBuf};

/// Marks a portable copy. Velopack's portable zip puts it in the package
/// root, one folder above the exe; a hand-made copy can put it next to the
/// exe.
const PORTABLE_MARKER: &str = ".portable";

/// The data folder of a portable copy, inside the folder holding the marker.
const PORTABLE_DATA: &str = "Slipstream-data";

/// The config root, or `None` when the OS reports no config directory.
pub fn config_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    portable_root(exe.as_deref()).or_else(|| dirs::config_dir().map(|dir| dir.join("Slipstream")))
}

/// The portable data folder when `exe` belongs to a portable copy.
fn portable_root(exe: Option<&Path>) -> Option<PathBuf> {
    let dir = exe?.parent()?;
    [Some(dir), dir.parent()]
        .into_iter()
        .flatten()
        .find(|d| d.join(PORTABLE_MARKER).is_file())
        .map(|d| d.join(PORTABLE_DATA))
}

/// Rolling log files.
pub fn logs_dir(root: &Path) -> PathBuf {
    root.join("logs")
}

/// Recorded track outlines (W10), one file per track id.
pub fn tracks_dir(root: &Path) -> PathBuf {
    root.join("tracks")
}

/// Crash reports waiting for review (PKG-07).
pub fn crashes_dir(root: &Path) -> PathBuf {
    root.join("crashes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_marker_next_to_or_above_the_exe() {
        let base = std::env::temp_dir().join(format!("slipstream-portable-{}", std::process::id()));
        let current = base.join("current");
        std::fs::create_dir_all(&current).unwrap();
        let exe = current.join("slipstream.exe");

        assert_eq!(portable_root(Some(&exe)), None);
        std::fs::write(base.join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(portable_root(Some(&exe)), Some(base.join(PORTABLE_DATA)));
        std::fs::write(current.join(PORTABLE_MARKER), "").unwrap();
        assert_eq!(portable_root(Some(&exe)), Some(current.join(PORTABLE_DATA)));

        let _ = std::fs::remove_dir_all(&base);
    }
}
