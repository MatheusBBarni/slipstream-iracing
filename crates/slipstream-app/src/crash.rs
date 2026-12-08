//! Crash reports (PKG-07, NFR-21, NFR-24).
//!
//! A panic writes `crash-<time>.txt` into the crashes folder: the version,
//! OS, panic message and location, a backtrace, and the last lines of the
//! log. A native crash writes `crash-<ticks>.dmp` through
//! `slipstream_win::install_crash_dumps`. Nothing is sent by itself: the user
//! reviews the files in Settings > Advanced and sends them, which needs
//! crash reports turned on (opt-in) and a build with a report endpoint.
//!
//! Logs never contain driver names or customer IDs (NFR-24), so the log tail
//! is safe to include. A minidump holds thread stacks, which can contain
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
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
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
    let mut file = fs::File::create(dir.join(format!("crash-{secs}.txt")))?;
    file.write_all(report.as_bytes())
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
    lines[start..].to_vec()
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
