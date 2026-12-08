//! Crash reports (PKG-07, NFR-21, NFR-24).
//!
//! A panic writes `crash-<time>.txt` into the crashes folder: the version,
//! OS, panic message and location, a backtrace, and the last lines of the
//! log. A native crash writes `crash-<ticks>.dmp` through
//! `slipstream_win::install_crash_dumps`. Nothing is sent by itself: the user
//! reviews the files in Settings > Advanced and sends them, which needs
//! crash reports turned on (opt-in) and a build with a report endpoint.
//!
//! Logs never contain driver names or customer IDs (NFR-24), and the user's
//! profile folder is replaced with `%USERPROFILE%` in the copied log tail. A
//! panic a widget boundary catches (NFR-11) is logged, not reported, since the
//! app keeps running. A minidump holds thread stacks, which can contain
//! fragments of text the app was drawing; the settings page says so.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::updates::VERSION;

/// Report endpoint, set by the release workflow. Developer builds have none.
const ENDPOINT: Option<&str> = option_env!("SLIPSTREAM_CRASH_URL");

/// Log lines included in a report.
const LOG_TAIL: usize = 200;

/// Whether this build can send reports.
pub fn can_send() -> bool {
    ENDPOINT.is_some()
}

/// Installs the panic hook and the native dump handler. The default hook
/// still runs after the report is written.
pub fn install(crashes: PathBuf, logs: Option<PathBuf>) {
    if let Err(error) = slipstream_win::install_crash_dumps(&crashes) {
        tracing::debug!(%error, "native crash dumps are not available");
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if slipstream_widgets::widget::panic_is_caught() {
            // A widget boundary catches this one and the app keeps running
            // (NFR-11): log it, but it is not a crash.
            let location = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_default();
            tracing::error!(message = %panic_message(info), %location, "widget panicked");
            return;
        }
        if let Err(error) = write_report(&crashes, logs.as_deref(), info) {
            eprintln!("could not write a crash report: {error}");
        }
        previous(info);
    }));
}

fn panic_message(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".to_owned())
}

fn write_report(dir: &Path, logs: Option<&Path>, info: &PanicHookInfo<'_>) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs();
    let location = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()))
        .unwrap_or_else(|| "unknown".to_owned());
    let thread = std::thread::current();
    let report = format_report(
        secs,
        thread.name().unwrap_or("unnamed"),
        &panic_message(info),
        &location,
        &std::backtrace::Backtrace::force_capture().to_string(),
        &logs.map(log_tail).unwrap_or_default(),
    );
    let mut file = create_unique(dir, now.as_millis())?;
    file.write_all(report.as_bytes())
}

/// Creates `crash-<millis>.txt`, or `crash-<millis>-<n>.txt` when that name
/// is taken, so two panics close together never overwrite each other.
fn create_unique(dir: &Path, millis: u128) -> std::io::Result<fs::File> {
    let open = |name: String| {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(name))
    };
    let mut result = open(format!("crash-{millis}.txt"));
    let mut n = 1;
    while n < 100
        && result
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
    {
        result = open(format!("crash-{millis}-{n}.txt"));
        n += 1;
    }
    result
}

fn format_report(
    secs: u64,
    thread: &str,
    message: &str,
    location: &str,
    backtrace: &str,
    log: &[String],
) -> String {
    let mut out = String::new();
    out.push_str("Slipstream crash report\n");
    out.push_str(&format!("version: {VERSION}\n"));
    out.push_str(&format!(
        "os: {} {}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    out.push_str(&format!("time (unix): {secs}\n"));
    out.push_str(&format!("thread: {thread}\n"));
    out.push_str(&format!("panic: {message}\n"));
    out.push_str(&format!("at: {location}\n\n"));
    out.push_str("backtrace:\n");
    out.push_str(backtrace);
    out.push_str("\n\nlast log lines:\n");
    for line in log {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The last [`LOG_TAIL`] lines of the newest log file in `dir`.
fn log_tail(dir: &Path) -> Vec<String> {
    let newest = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    let Some(entry) = newest else {
        return Vec::new();
    };
    let Ok(file) = fs::File::open(entry.path()) else {
        return Vec::new();
    };
    let lines: Vec<String> = BufReader::new(file).lines().map_while(Result::ok).collect();
    let start = lines.len().saturating_sub(LOG_TAIL);
    let home = dirs::home_dir().map(|h| h.display().to_string());
    lines[start..]
        .iter()
        .map(|line| scrub(line, home.as_deref()))
        .collect()
}

/// Replaces the user's profile folder, which holds their Windows account
/// name, with `%USERPROFILE%` (PKG-07: no personal data in reports). Debug
/// formatting doubles backslashes, so both spellings are replaced.
fn scrub(line: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|h| h.len() > 3) else {
        return line.to_owned();
    };
    let escaped = home.replace('\\', "\\\\");
    let mut out = line.to_owned();
    if escaped != home {
        out = out.replace(&escaped, "%USERPROFILE%");
    }
    out.replace(home, "%USERPROFILE%")
}

/// A saved report file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Reports waiting for review, oldest first.
pub fn pending(dir: &Path) -> Vec<Report> {
    let mut out: Vec<Report> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?;
            let ours =
                name.starts_with("crash-") && (name.ends_with(".txt") || name.ends_with(".dmp"));
            ours.then(|| Report {
                bytes: entry.metadata().map(|m| m.len()).unwrap_or_default(),
                path,
            })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Deletes every pending report.
pub fn delete_all(dir: &Path) -> usize {
    pending(dir)
        .into_iter()
        .filter(|r| fs::remove_file(&r.path).is_ok())
        .count()
}

/// Sends every pending report to the endpoint, deleting each one that was
/// accepted. Blocking: run it on a background thread. Returns how many were
/// sent.
pub fn send_all(dir: &Path) -> Result<usize, String> {
    let Some(endpoint) = ENDPOINT else {
        return Err("this build has no crash report address".to_owned());
    };
    let mut sent = 0;
    for report in pending(dir) {
        let body = fs::read(&report.path).map_err(|e| e.to_string())?;
        let name = report
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("crash")
            .to_owned();
        ureq::post(endpoint)
            .header("Content-Type", "application/octet-stream")
            .header("X-Slipstream-Version", VERSION)
            .header("X-Slipstream-File", &name)
            .send(&body[..])
            .map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&report.path);
        sent += 1;
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_has_the_facts_and_the_log_tail() {
        let text = format_report(
            7,
            "main",
            "boom",
            "src/x.rs:1",
            "frame 0",
            &["log a".to_owned(), "log b".to_owned()],
        );
        assert!(text.contains(&format!("version: {VERSION}")));
        assert!(text.contains("panic: boom"));
        assert!(text.contains("at: src/x.rs:1"));
        assert!(text.ends_with("log a\nlog b\n"));
    }

    #[test]
    fn pending_lists_only_crash_files_and_delete_all_removes_them() {
        let dir =
            std::env::temp_dir().join(format!("slipstream-crash-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("crash-2.txt"), "b").unwrap();
        fs::write(dir.join("crash-1.dmp"), "a").unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        let names: Vec<_> = pending(&dir)
            .iter()
            .map(|r| r.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["crash-1.dmp", "crash-2.txt"]);
        assert_eq!(delete_all(&dir), 2);
        assert!(pending(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scrub_hides_the_profile_folder_in_both_spellings() {
        let home = r"C:\Users\Jane Doe";
        let line = r#"saved path="C:\\Users\\Jane Doe\\AppData" and C:\Users\Jane Doe\x"#;
        assert_eq!(
            scrub(line, Some(home)),
            r#"saved path="%USERPROFILE%\\AppData" and %USERPROFILE%\x"#
        );
        assert_eq!(scrub("plain", None), "plain");
    }

    #[test]
    fn log_tail_keeps_the_last_lines() {
        let dir = std::env::temp_dir().join(format!("slipstream-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
        fs::write(dir.join("slipstream.log"), text).unwrap();
        let tail = log_tail(&dir);
        assert_eq!(tail.len(), LOG_TAIL);
        assert_eq!(tail.last().map(String::as_str), Some("line 299"));
        let _ = fs::remove_dir_all(&dir);
    }
}
