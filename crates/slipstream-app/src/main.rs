//! Slipstream: native overlays for iRacing.
//!
//! Starts logging and the single-instance guard, then the GPUI app: the
//! controller (config, profiles, telemetry), one transparent canvas per
//! monitor, the tray, global hotkeys and, unless started minimised, the
//! settings window.
//!
//! Flags: `--safe-mode` (PLAT-33), `--replay <file.ibt>` (PLAT-34),
//! `--mock` (sample data, EDIT-05), `--minimised`, `--edit` (start in edit mode).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod controller;
mod crash;
mod hotkeys;
mod layout_map;
mod logging;
mod overlay;
mod paths;
mod screens;
mod settings;
mod stream;
mod tray;
mod updates;

use std::path::PathBuf;

use gpui_kit::AppContext as _;
use gpui_kit::component::{Theme as KitTheme, ThemeMode};

use crate::controller::{Controller, ControllerHandle, LaunchOptions};

fn parse_args(args: impl IntoIterator<Item = std::ffi::OsString>) -> anyhow::Result<LaunchOptions> {
    let mut options = LaunchOptions::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--safe-mode" => options.safe_mode = true,
            "--mock" => options.mock = true,
            "--edit" => options.edit = true,
            "--minimised" | "--minimized" => options.minimised = true,
            "--replay" => {
                let path = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--replay needs a file"))?;
                options.replay = Some(PathBuf::from(path));
            }
            other => anyhow::bail!("unknown option {other}"),
        }
    }
    Ok(options)
}

fn main() -> anyhow::Result<()> {
    // PKG-02: installer hooks run before anything else. May exit the process
    // during install, update or uninstall.
    let restarted_by_update = updates::run_installer_hooks();

    let options = parse_args(std::env::args_os().skip(1))?;
    let root = paths::config_root();
    let logs = root.as_deref().map(paths::logs_dir);
    if let Some(dir) = &logs
        && let Err(error) = std::fs::create_dir_all(dir)
    {
        eprintln!("could not create the logs folder: {error}");
    }
    let _log_guard = logging::init(logs.as_deref());
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Slipstream starting");
    // PKG-07: panics and native crashes leave a report for the user to review.
    if let Some(root) = &root {
        crash::install(paths::crashes_dir(root), logs.clone());
    }

    // PLAT-32: one instance only.
    let _instance = match slipstream_win::acquire_single_instance("Slipstream.SingleInstance") {
        Ok(Some(guard)) => Some(guard),
        Ok(None) => {
            tracing::info!("another instance is running; exiting");
            return Ok(());
        }
        Err(error) => {
            tracing::warn!(%error, "single-instance check unavailable");
            None
        }
    };
    // PKG-02: a downloaded update installs now, before the app starts. Only
    // the instance holding the lock may apply it, so a second launch never
    // replaces the install under a running one.
    if !restarted_by_update {
        updates::apply_pending_update();
    }

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        // The tray and hotkeys keep the app running with no window open, so
        // quitting is explicit: tray Quit, or closing settings with
        // close-to-tray off.
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            slipstream_widgets::hud::init(cx);
            KitTheme::change(ThemeMode::Dark, None, cx);

            let controller = cx.new(|cx| Controller::new(&options, cx));
            cx.set_global(ControllerHandle(controller.clone()));
            controller.update(cx, |c, cx| c.start(cx));
            if options.edit {
                controller.update(cx, |c, cx| c.set_editing(true, cx));
            }
            tray::install(cx);
            hotkeys::install(cx);

            let start_minimised = controller.read(cx).config().general.start_minimised;
            if !(options.minimised || start_minimised) {
                settings::open(cx);
            }
        });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_args;

    fn parse(args: &[&str]) -> anyhow::Result<crate::controller::LaunchOptions> {
        parse_args(args.iter().map(std::ffi::OsString::from))
    }

    #[test]
    fn flags_parse() {
        let o = parse(&["--safe-mode", "--mock", "--minimised", "--edit"]).unwrap();
        assert!(o.safe_mode && o.mock && o.minimised && o.edit);
        let o = parse(&["--replay", "race.ibt"]).unwrap();
        assert_eq!(o.replay.as_deref(), Some(std::path::Path::new("race.ibt")));
        assert!(parse(&["--replay"]).is_err());
        assert!(parse(&["--nope"]).is_err());
    }
}
