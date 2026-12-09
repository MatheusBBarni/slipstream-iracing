//! The app's single owner of configuration and overlay state.
//!
//! [`Controller`] holds the config, the profiles and the undo history, starts
//! the telemetry service, and keeps one transparent canvas window per monitor
//! that hosts an enabled widget (PLAT-10). Every change goes through it, is
//! applied live to the canvases (PLAT-22) and saved shortly after.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Global, SharedString,
    Subscription, Task, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, px, size,
};
use slipstream_config::{
    AppConfig, ConfigStore, History, LoadNotice, MonitorKey, Profile, SessionKind, StreamCanvas,
    Theme, WidgetInstance, WidgetKind, recover_layout, select_profile,
};
use slipstream_model::RaceSnapshot;
use slipstream_model::snapshot::Connection;
use slipstream_telemetry::service::{
    ServiceCommand, ServiceOptions, ServiceStatus, TelemetryService,
};
use slipstream_telemetry::source::{ReplayCommand, SourceRequest};
use slipstream_widgets::visibility::session_kind;
use slipstream_widgets::widgets::ddu::DduLibrary;
use slipstream_widgets::{HudEvent, HudPalette, PresentEnv, model_units};
use slipstream_win::{InputMode, NativeWindow};

use crate::crash;
use crate::overlay::OverlayCanvas;
use crate::paths;
use crate::screens::{Screen, rect_on_screen, screens};
use crate::stream::{self, StreamView};
use crate::updates::{self, UpdateState};

/// How long after the last change the config is written.
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// How often monitors, topmost and full screen are checked.
const TICK: Duration = Duration::from_secs(2);
/// How long the startup update check waits, so the telemetry thread can first
/// report a session that is already live (it polls the sim every second).
/// Until then the status reads `Waiting`, and the check must not download
/// during a session (PKG-02).
const UPDATE_GRACE: Duration = Duration::from_secs(10);

/// Runs a Win32 window call on the next turn of the main loop, outside any
/// App update: `SetWindowPos` sends messages that GPUI handles synchronously
/// and would otherwise find the App already borrowed.
fn win32_later(cx: &mut Context<Controller>, f: impl FnOnce() + 'static) {
    cx.spawn(async move |_, _| f()).detach();
}

/// Command-line options.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    /// Start with every widget off and the default theme (PLAT-33).
    pub safe_mode: bool,
    /// Play this `.ibt` file instead of waiting for iRacing.
    pub replay: Option<PathBuf>,
    /// Use the mock sim (layout editing without iRacing, EDIT-05).
    pub mock: bool,
    /// Do not open the settings window at start.
    pub minimised: bool,
    /// Start in edit mode.
    pub edit: bool,
}

struct StreamWindow {
    window: AnyWindowHandle,
    view: Entity<StreamView>,
}

struct Canvas {
    key: MonitorKey,
    window: AnyWindowHandle,
    view: Entity<OverlayCanvas>,
    native: Option<NativeWindow>,
    _events: Subscription,
}

/// The session, car and class that last chose a profile (PLAT-21).
#[derive(Debug, Clone, PartialEq)]
struct AutoKey {
    session: Option<SessionKind>,
    car_path: Option<String>,
    car_class: Option<String>,
}

/// The global handle to the controller.
pub struct ControllerHandle(pub Entity<Controller>);

impl Global for ControllerHandle {}

/// The controller, if the app has started.
pub fn controller(cx: &App) -> Option<Entity<Controller>> {
    cx.try_global::<ControllerHandle>().map(|h| h.0.clone())
}

/// Runs `f` on the controller after the current event, when no window is
/// being updated (canvas handlers call this so the controller may update
/// their windows).
pub fn with_controller(
    cx: &mut App,
    f: impl FnOnce(&mut Controller, &mut Context<Controller>) + 'static,
) {
    if let Some(controller) = controller(cx) {
        cx.defer(move |cx| controller.update(cx, f));
    }
}

pub struct Controller {
    root: Option<PathBuf>,
    store: Option<ConfigStore>,
    config: AppConfig,
    profiles: Vec<Profile>,
    history: History<Profile>,
    editing: bool,
    /// The window in front when edit mode started (usually the sim). Edit
    /// mode activates the canvases, so leaving it gives the foreground back.
    foreground_before_edit: Option<slipstream_win::NativeWindow>,
    /// Edit mode switched to sample data because no sim was running, and
    /// switches back to the live sim when it ends (EDIT-05).
    sample_for_edit: bool,
    overlays_visible: bool,
    safe_mode: bool,
    status: ServiceStatus,
    service: Option<TelemetryService>,
    snapshot: Arc<RaceSnapshot>,
    screens: Vec<Screen>,
    canvases: Vec<Canvas>,
    opening: Vec<MonitorKey>,
    /// The stream canvas (STR-01), when open.
    stream: Option<StreamWindow>,
    stream_opening: bool,
    notices: Vec<SharedString>,
    fullscreen_noticed: bool,
    auto_key: Option<AutoKey>,
    replay_path: Option<PathBuf>,
    save_task: Option<Task<()>>,
    /// Update check (PKG-02).
    update: UpdateState,
    /// A check is due once no live session is running.
    update_due: bool,
    /// No check runs before this: see [`UPDATE_GRACE`].
    updates_from: Instant,
    /// Crash reports are being sent.
    crash_sending: bool,
    /// `last_seen_version` changed at start and must be saved.
    version_changed: bool,
}

/// What a load notice means for the driver, in their words, or `None` when it
/// changes nothing they can see. File names and schema versions go to the log
/// only. A notice's `reason` goes nowhere near it: the parser quotes the text
/// it rejected, friends' customer IDs included (NFR-24), and the log tail is
/// part of a crash report. The rejected file is kept at `corrupt` for diagnosis.
fn describe_notice(notice: &LoadNotice, config: &AppConfig) -> Option<String> {
    match notice {
        LoadNotice::Migrated { path, from, to } => {
            tracing::info!(?path, from, to, "settings file migrated");
            // v2 moved the old default edit shortcut (see `config_v1_to_v2`).
            let config_file = path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("config.toml"));
            (config_file
                && *from < 2
                && config.hotkeys.toggle_edit_mode == slipstream_config::DEFAULT_EDIT_MODE_HOTKEY)
                .then(|| {
                    format!(
                        "The shortcut for editing the layout is now {}. Ctrl+Shift+E is \
                         taken by AMD Software on many PCs. You can change it under Shortcuts.",
                        slipstream_config::DEFAULT_EDIT_MODE_HOTKEY
                    )
                })
        }
        LoadNotice::RecoveredFromBackup { path, corrupt, .. } => {
            tracing::warn!(?path, ?corrupt, "restored settings from a backup");
            Some(
                "Some settings could not be read, so Slipstream went back to the last copy \
                 it saved. Your most recent changes may be missing."
                    .to_owned(),
            )
        }
        LoadNotice::ResetToDefaults { corrupt, .. } => {
            tracing::warn!(?corrupt, "settings reset to defaults");
            Some(
                "Your settings could not be read, so Slipstream started with the default \
                 settings."
                    .to_owned(),
            )
        }
        LoadNotice::ProfileDropped { corrupt, .. } => {
            tracing::warn!(?corrupt, "profile left out");
            Some(
                "One of your profiles could not be read, so it was left out. Its file is \
                 kept in the settings folder (Advanced > Open settings folder)."
                    .to_owned(),
            )
        }
        other => {
            tracing::info!(?other, "settings notice");
            None
        }
    }
}

impl Controller {
    pub fn new(options: &LaunchOptions, cx: &mut Context<Self>) -> Self {
        let root = paths::config_root();
        let mut notices: Vec<SharedString> = Vec::new();
        let store = match root.as_ref().map(ConfigStore::open) {
            Some(Ok(store)) => Some(store),
            Some(Err(error)) => {
                tracing::error!(%error, "could not open the config folder");
                notices.push(
                    "Slipstream cannot save settings on this PC, so changes last until it \
                     closes. The log has the details."
                        .into(),
                );
                None
            }
            None => {
                notices.push(
                    "Slipstream cannot save settings on this PC, so changes last until it \
                     closes."
                        .into(),
                );
                None
            }
        };

        let mut config = AppConfig::default();
        if let Some(store) = &store {
            match store.load_config() {
                Ok(loaded) => {
                    config = loaded.value;
                    notices.extend(
                        loaded
                            .notices
                            .iter()
                            .filter_map(|n| describe_notice(n, &config))
                            .map(SharedString::from),
                    );
                }
                Err(error) => {
                    tracing::error!(%error, "could not read config.toml");
                    notices.push(
                        "Your settings could not be read, so Slipstream is using the default \
                         settings for now."
                            .into(),
                    );
                }
            }
        }

        let screens = screens(cx);
        let primary = screens
            .first()
            .map(|s| s.key.clone())
            .unwrap_or_else(|| MonitorKey::new("primary", 1920, 1080));
        let mut profiles = match &store {
            Some(store) => match store.ensure_profiles(&primary) {
                Ok(loaded) => {
                    notices.extend(
                        loaded
                            .notices
                            .iter()
                            .filter_map(|n| describe_notice(n, &config))
                            .map(SharedString::from),
                    );
                    loaded.value
                }
                Err(error) => {
                    tracing::error!(%error, "could not read profiles");
                    notices.push(format!("Could not read the profiles: {error}").into());
                    Profile::presets(&primary)
                }
            },
            None => Profile::presets(&primary),
        };
        if profiles.is_empty() {
            profiles = Profile::presets(&primary);
        }
        let keys: Vec<MonitorKey> = screens.iter().map(|s| s.key.clone()).collect();
        for profile in &mut profiles {
            let moved = recover_layout(&mut profile.widgets, &keys, &primary);
            if !moved.is_empty() {
                tracing::info!(
                    profile_widgets = moved.len(),
                    "moved widgets from a missing monitor"
                );
            }
        }
        if !profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&config.active_profile))
            && let Some(first) = profiles.first()
        {
            config.active_profile = first.name.clone();
        }

        let source = match (&options.replay, options.mock) {
            (Some(path), _) => SourceRequest::Replay(path.clone()),
            (None, true) => SourceRequest::Mock,
            (None, false) => SourceRequest::Live,
        };
        let service = match TelemetryService::spawn(ServiceOptions {
            source,
            track_cache_dir: root.as_deref().map(paths::tracks_dir),
            ..ServiceOptions::default()
        }) {
            Ok(service) => Some(service),
            Err(error) => {
                tracing::error!(%error, "could not start the telemetry thread");
                notices.push(
                    "Slipstream could not start reading iRacing data. Restart Slipstream; \
                     if it happens again, the log has the details."
                        .into(),
                );
                None
            }
        };

        // PKG-09: say so once after an update; release notes are in Advanced.
        if let Some(notice) = updates::after_update_notice(config.last_seen_version.as_deref()) {
            notices.push(notice.into());
        }
        let version_changed = config.last_seen_version.as_deref() != Some(updates::VERSION);
        config.last_seen_version = Some(updates::VERSION.to_owned());
        // PKG-07: a crash last time left a report to review.
        if root
            .as_deref()
            .is_some_and(|root| !crash::pending(&paths::crashes_dir(root)).is_empty())
        {
            notices.push(
                "Slipstream closed unexpectedly last time. Settings > Advanced shows the \n                 crash report."
                    .into(),
            );
        }

        let safe_mode = options.safe_mode || config.general.safe_mode;
        let active = profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&config.active_profile))
            .cloned()
            .unwrap_or_default();
        let this = Self {
            root,
            store,
            config,
            profiles,
            history: History::new(active),
            editing: false,
            foreground_before_edit: None,
            sample_for_edit: false,
            overlays_visible: true,
            safe_mode,
            status: ServiceStatus::default(),
            service,
            snapshot: Arc::new(RaceSnapshot::default()),
            screens,
            canvases: Vec::new(),
            opening: Vec::new(),
            stream: None,
            stream_opening: false,
            notices,
            fullscreen_noticed: false,
            auto_key: None,
            replay_path: options.replay.clone(),
            save_task: None,
            update: UpdateState::Idle,
            update_due: true,
            updates_from: Instant::now() + UPDATE_GRACE,
            crash_sending: false,
            version_changed,
        };
        this.set_palette(cx);
        this
    }

    /// Starts the snapshot and status pumps and opens the canvases.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        if let Some(service) = &self.service {
            let mut snapshots = service.snapshots();
            cx.spawn(async move |this, cx| {
                while snapshots.changed().await.is_ok() {
                    let snapshot = Arc::clone(&snapshots.borrow_and_update());
                    if this
                        .update(cx, |c, cx| c.on_snapshot(snapshot, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            let mut status = service.status();
            cx.spawn(async move |this, cx| {
                while status.changed().await.is_ok() {
                    let next = status.borrow_and_update().clone();
                    if this.update(cx, |c, cx| c.on_status(next, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |c, cx| c.tick(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        if self.version_changed {
            self.schedule_save(cx);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UPDATE_GRACE).await;
            let _ = this.update(cx, |c, cx| c.maybe_check_updates(cx));
        })
        .detach();
        self.apply(cx);
    }

    // ----- Reading -----

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    fn active_ix(&self) -> usize {
        self.profiles
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(&self.config.active_profile))
            .unwrap_or(0)
    }

    pub fn active(&self) -> Option<&Profile> {
        self.profiles.get(self.active_ix())
    }

    pub fn status(&self) -> &ServiceStatus {
        &self.status
    }

    /// Connected monitors, the main one first.
    pub fn screens(&self) -> &[Screen] {
        &self.screens
    }

    pub fn is_editing(&self) -> bool {
        self.editing
    }

    pub fn overlays_visible(&self) -> bool {
        self.overlays_visible
    }

    pub fn safe_mode(&self) -> bool {
        self.safe_mode
    }

    pub fn notices(&self) -> &[SharedString] {
        &self.notices
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn replay_path(&self) -> Option<&Path> {
        self.replay_path.as_deref()
    }

    // ----- Updates (PKG-02, PKG-03) -----

    pub fn update_state(&self) -> &UpdateState {
        &self.update
    }

    /// Asks for a check now (Settings > Advanced). It still waits for a live
    /// session to end.
    pub fn check_updates_now(&mut self, cx: &mut Context<Self>) {
        if self.update.can_check() {
            self.update_due = true;
            self.maybe_check_updates(cx);
        }
    }

    /// Runs a due check unless it is off, or a live session is running: the
    /// download must not compete with the sim (PKG-02).
    fn maybe_check_updates(&mut self, cx: &mut Context<Self>) {
        // Before the grace ends the status may still read `Waiting` during a
        // live session; the task started in `start` checks again then.
        if !self.update_due || Instant::now() < self.updates_from {
            return;
        }
        // One check at a time: two would download into the same folder. The
        // running one calls back here when it ends, while a check is still due.
        if matches!(self.update, UpdateState::Checking) {
            return;
        }
        if !self.config.general.update_check {
            self.update = UpdateState::Off;
            cx.notify();
            return;
        }
        if !updates::configured() {
            self.update_due = false;
            self.update = UpdateState::NotConfigured;
            cx.notify();
            return;
        }
        if self.status.connection == Connection::Live {
            self.update = UpdateState::WaitingForSession;
            cx.notify();
            return;
        }
        self.update_due = false;
        self.update = UpdateState::Checking;
        cx.notify();
        let channel = self.config.general.update_channel;
        let check = cx
            .background_executor()
            .spawn(async move { updates::check_and_download(channel) });
        cx.spawn(async move |this, cx| {
            let state = check.await;
            if let UpdateState::Failed(error) = &state {
                tracing::warn!(%error, "update check failed");
            }
            let _ = this.update(cx, |c, cx| {
                c.update = state;
                cx.notify();
                // The channel or the switch changed during the check.
                c.maybe_check_updates(cx);
            });
        })
        .detach();
    }

    // ----- Crash reports (PKG-07) -----

    fn crashes_dir(&self) -> Option<PathBuf> {
        self.root.as_deref().map(paths::crashes_dir)
    }

    pub fn crash_reports(&self) -> Vec<crash::Report> {
        self.crashes_dir()
            .map(|dir| crash::pending(&dir))
            .unwrap_or_default()
    }

    pub fn crash_sending(&self) -> bool {
        self.crash_sending
    }

    /// Sends the pending reports. Needs the opt-in (NFR-21).
    pub fn send_crash_reports(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.crashes_dir() else {
            return;
        };
        if !self.config.general.crash_reports || self.crash_sending {
            return;
        }
        self.crash_sending = true;
        cx.notify();
        let send = cx
            .background_executor()
            .spawn(async move { crash::send_all(&dir) });
        cx.spawn(async move |this, cx| {
            let result = send.await;
            let _ = this.update(cx, |c, cx| {
                c.crash_sending = false;
                match result {
                    Ok(sent) => {
                        c.notify_user(format!("Sent {sent} crash report file(s). Thank you."), cx)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "crash reports were not sent");
                        c.notify_user(format!("Crash reports were not sent: {error}"), cx);
                    }
                }
            });
        })
        .detach();
    }

    pub fn delete_crash_reports(&mut self, cx: &mut Context<Self>) {
        if let Some(dir) = self.crashes_dir() {
            crash::delete_all(&dir);
        }
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix < self.notices.len() {
            self.notices.remove(ix);
            cx.notify();
        }
    }

    pub fn notify_user(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let message = message.into();
        if !self.notices.contains(&message) {
            self.notices.push(message);
            cx.notify();
        }
    }

    // ----- Applying -----

    /// The theme in effect: the profile's override, else the global theme;
    /// the default theme in safe mode.
    fn theme(&self) -> Theme {
        if self.safe_mode {
            return Theme::default();
        }
        self.active()
            .and_then(|p| p.theme_override)
            .unwrap_or(self.config.theme)
    }

    fn set_palette(&self, cx: &mut App) {
        cx.set_global(HudPalette::from_theme(&self.theme()));
    }

    fn env(&self) -> PresentEnv {
        self.env_for(self.active())
    }

    /// The presentation environment for a profile's DDUs.
    fn env_for(&self, profile: Option<&Profile>) -> PresentEnv {
        let tables = profile.map(|p| p.ddus.as_slice()).unwrap_or_default();
        let (library, skipped) = DduLibrary::from_tables(tables);
        if skipped > 0 {
            tracing::warn!(skipped, "DDU definitions could not be read");
        }
        PresentEnv::new(model_units(&self.config.units))
            .with_friends(self.config.friends.iter().map(String::as_str))
            .with_ddus(Arc::new(library))
    }

    /// The widgets placed on `key`, as the canvas should show them.
    fn widgets_for(&self, key: &MonitorKey) -> Vec<WidgetInstance> {
        let Some(profile) = self.active() else {
            return Vec::new();
        };
        profile
            .widgets
            .iter()
            .filter(|w| &w.monitor == key)
            .cloned()
            .map(|mut w| {
                if self.safe_mode {
                    w.enabled = false;
                }
                w
            })
            .collect()
    }

    /// Monitors that need a canvas now.
    fn wanted(&self) -> Vec<Screen> {
        if !self.overlays_visible && !self.editing {
            return Vec::new();
        }
        self.screens
            .iter()
            .filter(|s| self.editing || self.widgets_for(&s.key).iter().any(|w| w.enabled))
            .cloned()
            .collect()
    }

    /// Applies config and layout to every canvas (PLAT-22), opening and
    /// closing canvases as needed.
    pub fn apply(&mut self, cx: &mut Context<Self>) {
        self.set_palette(cx);
        let wanted = self.wanted();
        // Close canvases no longer needed.
        let mut kept = Vec::with_capacity(self.canvases.len());
        for canvas in self.canvases.drain(..) {
            if wanted.iter().any(|s| s.key == canvas.key) {
                kept.push(canvas);
            } else {
                let _ = cx.update_window(canvas.window, |_, window, _| window.remove_window());
            }
        }
        self.canvases = kept;
        // Update the rest.
        let env = self.env();
        let hide_in_garage = self.config.general.hide_in_garage;
        for canvas in &self.canvases {
            let instances = self.widgets_for(&canvas.key);
            let env = env.clone();
            canvas.view.update(cx, |view, cx| {
                view.layer().update(cx, |layer, cx| {
                    layer.set_hide_in_garage(hide_in_garage, cx);
                    layer.set_env(env, cx);
                    layer.set_instances(instances, cx);
                });
                cx.notify();
            });
        }
        // Open missing ones.
        for screen in wanted {
            let open = self.canvases.iter().any(|c| c.key == screen.key)
                || self.opening.contains(&screen.key);
            if !open {
                self.open_canvas(screen, cx);
            }
        }
        self.apply_stream(cx);
        cx.notify();
    }

    // ----- Stream canvas (STR-01 to STR-03) -----

    /// The profile the stream canvas shows: the chosen one, else the active
    /// one (STR-02). A chosen profile that no longer exists falls back to the
    /// active one.
    pub fn stream_profile(&self) -> Option<&Profile> {
        self.config
            .stream
            .profile
            .as_ref()
            .and_then(|name| {
                self.profiles
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(name))
            })
            .or_else(|| self.active())
    }

    fn stream_layout(&self) -> (stream::StreamLayout, PresentEnv) {
        let primary = self.screens.first().map(|s| &s.key);
        let profile = self.stream_profile();
        let layout = match profile {
            Some(profile) => stream::layout(profile, primary, self.safe_mode),
            None => stream::layout(&Profile::default(), primary, self.safe_mode),
        };
        (layout, self.env_for(profile))
    }

    /// Opens, updates or closes the stream canvas to match the config.
    fn apply_stream(&mut self, cx: &mut Context<Self>) {
        if !self.config.stream.enabled {
            if let Some(stream) = self.stream.take() {
                let _ = cx.update_window(stream.window, |_, window, _| window.remove_window());
            }
            return;
        }
        if let Some(stream) = &self.stream {
            let (layout, env) = self.stream_layout();
            let settings = self.config.stream.clone();
            let hide_in_garage = self.config.general.hide_in_garage;
            let view = stream.view.clone();
            let updated = cx.update_window(stream.window, |_, window, cx| {
                view.update(cx, |view, cx| {
                    view.update(layout, env, &settings, hide_in_garage, window, cx);
                });
            });
            if updated.is_err() {
                // The window went away without its close hook (e.g. the OS
                // closed it); open a new one.
                self.stream = None;
                self.open_stream(cx);
            }
        } else if !self.stream_opening {
            self.open_stream(cx);
        }
    }

    fn open_stream(&mut self, cx: &mut Context<Self>) {
        self.stream_opening = true;
        let (width, height) = StreamCanvas::SIZE;
        let bounds = Bounds::centered(None, size(px(width as f32), px(height as f32)), cx);
        let settings = self.config.stream.clone();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Slipstream stream canvas".into()),
                ..TitlebarOptions::default()
            }),
            // A normal window: not topmost, not click-through, and it does
            // not take focus from the sim when it opens (STR-01).
            focus: false,
            show: true,
            kind: WindowKind::Normal,
            // Resizable: OBS captures any size, and the layout scales to fit.
            is_resizable: true,
            window_background: stream::appearance(settings.background),
            ..WindowOptions::default()
        };
        let (layout, env) = self.stream_layout();
        let hide_in_garage = self.config.general.hide_in_garage;
        let task = crate::overlay::open_see_through_window(options, cx, move |window, cx| {
            window.on_window_should_close(cx, |_, cx| {
                // Closing the window turns the stream canvas off.
                with_controller(cx, |c, cx| {
                    c.stream = None;
                    c.update_config(cx, |config| config.stream.enabled = false);
                });
                true
            });
            cx.new(|cx| StreamView::new(layout, env, &settings, hide_in_garage, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = task.await;
            let _ = this.update(cx, |c, cx| {
                c.stream_opening = false;
                match opened {
                    Ok((window, view)) => {
                        c.stream = Some(StreamWindow { window, view });
                        // The config may have changed while it opened.
                        c.apply_stream(cx);
                        let snapshot = Arc::clone(&c.snapshot);
                        c.push_snapshot(snapshot, cx);
                    }
                    Err(error) => {
                        tracing::error!(%error, "could not open the stream canvas");
                        c.notify_user(format!("The stream canvas could not open: {error}"), cx);
                        c.update_config(cx, |config| config.stream.enabled = false);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Turns the stream canvas on or off.
    pub fn set_stream(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.update_config(cx, |c| c.stream.enabled = enabled);
    }

    fn open_canvas(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.opening.push(screen.key.clone());
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(screen.bounds)),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id: Some(screen.display),
            window_background: WindowBackgroundAppearance::Transparent,
            ..WindowOptions::default()
        };
        let key = screen.key.clone();
        let instances = self.widgets_for(&key);
        let env = self.env();
        let size = screen.size();
        let hide_in_garage = self.config.general.hide_in_garage;
        let task = crate::overlay::open_see_through_window(options, cx, move |_, cx| {
            cx.new(|cx| OverlayCanvas::new(key, instances, env, size, hide_in_garage, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = task.await;
            let _ = this.update(cx, |c, cx| c.canvas_opened(screen, opened, cx));
        })
        .detach();
    }

    fn canvas_opened(
        &mut self,
        screen: Screen,
        opened: anyhow::Result<(AnyWindowHandle, Entity<OverlayCanvas>)>,
        cx: &mut Context<Self>,
    ) {
        self.opening.retain(|k| k != &screen.key);
        let (window, view) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                tracing::error!(%error, "could not open an overlay window");
                self.notify_user(format!("An overlay window could not open: {error}"), cx);
                return;
            }
        };
        let layer = view.read(cx).layer().clone();
        let key = screen.key.clone();
        let events = cx.subscribe(&layer, move |_, _, event: &HudEvent, cx| {
            let key = key.clone();
            let event = event.clone();
            // The layer's window is mid-dispatch; act once it is released.
            with_controller(cx, move |c, cx| c.on_hud_event(&key, &event, cx));
        });
        let native = cx
            .update_window(window, |_, window, _| NativeWindow::from_handle(window))
            .ok()
            .and_then(Result::ok);
        match native {
            Some(native) => win32_later(cx, move || {
                if let Err(error) = slipstream_win::fit_to_monitor(native) {
                    tracing::warn!(%error, "could not fit an overlay window to its monitor");
                }
            }),
            None if cfg!(windows) => {
                tracing::warn!("overlay window has no Win32 handle; it may take focus");
            }
            None => {}
        }
        self.canvases.push(Canvas {
            key: screen.key,
            window,
            view,
            native,
            _events: events,
        });
        self.style_canvases(cx);
        // The layout may have changed while the window opened.
        self.apply(cx);
        let snapshot = Arc::clone(&self.snapshot);
        self.push_snapshot(snapshot, cx);
    }

    /// Applies click-through and edit mode to every canvas (PLAT-11/12/14).
    fn style_canvases(&mut self, cx: &mut Context<Self>) {
        let editing = self.editing;
        let mode = if editing {
            InputMode::Interactive
        } else {
            InputMode::Locked
        };
        let natives: Vec<NativeWindow> = self.canvases.iter().filter_map(|c| c.native).collect();
        win32_later(cx, move || {
            for native in natives {
                if let Err(error) = slipstream_win::apply_overlay_style(native, mode) {
                    tracing::warn!(%error, "could not style an overlay window");
                }
            }
        });
        for canvas in &self.canvases {
            let view = canvas.view.clone();
            let _ = cx.update_window(canvas.window, |_, window, cx| {
                view.update(cx, |view, cx| view.set_editing(editing, window, cx));
            });
        }
    }

    fn push_snapshot(&mut self, snapshot: Arc<RaceSnapshot>, cx: &mut Context<Self>) {
        let now = Instant::now();
        for canvas in &self.canvases {
            let snapshot = Arc::clone(&snapshot);
            let layer = canvas.view.read(cx).layer().clone();
            layer.update(cx, |layer, cx| layer.push_snapshot(snapshot, now, cx));
        }
        if let Some(stream) = &self.stream {
            let layer = stream.view.read(cx).layer().clone();
            layer.update(cx, |layer, cx| layer.push_snapshot(snapshot, now, cx));
        }
    }

    // ----- Events -----

    fn on_snapshot(&mut self, snapshot: Arc<RaceSnapshot>, cx: &mut Context<Self>) {
        self.snapshot = Arc::clone(&snapshot);
        self.auto_switch(&snapshot, cx);
        self.push_snapshot(snapshot, cx);
    }

    fn on_status(&mut self, status: ServiceStatus, cx: &mut Context<Self>) {
        if status.connection != Connection::Live {
            self.fullscreen_noticed = false;
        }
        self.status = status;
        // A check that waited for the session runs once it ends (PKG-02).
        self.maybe_check_updates(cx);
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        // PLAT-05: a one-time notice when the sim runs exclusive full screen.
        if self.status.connection == Connection::Live
            && !self.fullscreen_noticed
            && slipstream_win::exclusive_fullscreen_active()
        {
            self.fullscreen_noticed = true;
            self.notify_user(
                "iRacing is running in exclusive full screen, which hides overlays. \
                 Set its display mode to borderless window.",
                cx,
            );
        }
        // Risk R5: keep canvases above the sim after Alt-Tab and mode changes.
        if !self.editing {
            let natives: Vec<NativeWindow> =
                self.canvases.iter().filter_map(|c| c.native).collect();
            win32_later(cx, move || {
                for native in natives {
                    let _ = slipstream_win::reassert_topmost(native);
                }
            });
        }
        // PLAT-13/15: follow monitors being added or removed.
        let now = screens(cx);
        if now != self.screens {
            self.screens = now;
            self.recover_layouts();
            for canvas in self.canvases.drain(..) {
                let _ = cx.update_window(canvas.window, |_, window, _| window.remove_window());
            }
            self.apply(cx);
        }
    }

    fn auto_switch(&mut self, snapshot: &RaceSnapshot, cx: &mut Context<Self>) {
        if self.config.auto_switch.is_empty() || snapshot.connection == Connection::Waiting {
            return;
        }
        let player = snapshot.session_info.as_ref().and_then(|info| {
            let ix = i32::try_from(info.player_car_ix()?).ok()?;
            info.driver_info.drivers.iter().find(|d| d.car_idx == ix)
        });
        let key = AutoKey {
            session: session_kind(snapshot.session.session_type),
            car_path: player.map(|p| p.car_path.clone()),
            car_class: player.map(|p| p.car_class_short_name.clone()),
        };
        if self.auto_key.as_ref() == Some(&key) {
            return;
        }
        let choice = select_profile(
            &self.config.auto_switch,
            key.session,
            key.car_path.as_deref(),
            key.car_class.as_deref(),
        )
        .map(str::to_owned);
        self.auto_key = Some(key);
        if let Some(name) = choice
            && !name.eq_ignore_ascii_case(&self.config.active_profile)
            && self
                .profiles
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&name))
        {
            tracing::info!("auto-switching profile");
            self.switch_profile(&name, cx);
        }
    }

    fn on_hud_event(&mut self, key: &MonitorKey, event: &HudEvent, cx: &mut Context<Self>) {
        match event {
            HudEvent::Moved(rects) => self.edit_profile(cx, |profile| {
                for (id, rect) in rects {
                    if let Some(widget) = profile.widget_mut(id) {
                        widget.rect = *rect;
                        widget.monitor = key.clone();
                    }
                }
            }),
            HudEvent::LockChanged(changes) => self.edit_profile(cx, |profile| {
                for (id, locked) in changes {
                    if let Some(widget) = profile.widget_mut(id) {
                        widget.locked = *locked;
                    }
                }
            }),
            HudEvent::Delete(ids) => self.edit_profile(cx, |profile| {
                for id in ids {
                    profile.remove_widget(id);
                }
            }),
            HudEvent::Undo => self.undo(cx),
            HudEvent::Redo => self.redo(cx),
            HudEvent::Inspect(id) => crate::settings::inspect(id.clone(), cx),
            HudEvent::SelectionChanged(_) => {}
        }
    }

    // ----- Changing -----

    /// Changes the active profile as one undo step, applies and saves it.
    pub fn edit_profile(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Profile)) {
        let ix = self.active_ix();
        let Some(current) = self.profiles.get(ix) else {
            return;
        };
        let mut next = current.clone();
        f(&mut next);
        next.normalise();
        if &next == current {
            return;
        }
        self.history.push(next.clone());
        self.profiles[ix] = next;
        self.schedule_save(cx);
        self.apply(cx);
    }

    /// Changes one widget of the active profile.
    pub fn edit_widget(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut WidgetInstance),
    ) {
        self.edit_profile(cx, |profile| {
            if let Some(widget) = profile.widget_mut(id) {
                f(widget);
            }
        });
    }

    /// Moves a widget to another monitor, keeping its relative position, as
    /// one undo step. Its size is kept, shrunk only if the monitor is smaller.
    pub fn move_widget_to_screen(
        &mut self,
        id: &str,
        monitor: &MonitorKey,
        cx: &mut Context<Self>,
    ) {
        self.edit_widget(id, cx, |widget| {
            if &widget.monitor == monitor {
                return;
            }
            widget.rect = rect_on_screen(widget.rect, &widget.monitor, monitor);
            widget.monitor = monitor.clone();
        });
    }

    /// Places a widget at `rect` on `monitor`, as one undo step (the layout
    /// map in settings).
    pub fn place_widget(
        &mut self,
        id: &str,
        monitor: &MonitorKey,
        rect: slipstream_config::LogicalRect,
        cx: &mut Context<Self>,
    ) {
        let (width, height) = (f64::from(monitor.width), f64::from(monitor.height));
        self.edit_widget(id, cx, |widget| {
            widget.monitor = monitor.clone();
            widget.rect = rect.clamped_inside(width, height);
        });
    }

    /// Adds a widget of `kind` to `monitor`, centred (EDIT-03).
    pub fn add_widget(&mut self, kind: WidgetKind, monitor: &MonitorKey, cx: &mut Context<Self>) {
        let (w, h) = kind.default_size();
        let (mw, mh) = (f64::from(monitor.width), f64::from(monitor.height));
        let at = (((mw - w) / 2.0).max(0.0), ((mh - h) / 2.0).max(0.0));
        self.add_widget_at(kind, monitor, at, cx);
    }

    /// Adds a widget of `kind` to `monitor` at its default size, with its
    /// top-left corner at `at` and kept on the screen (EDIT-03). Returns its id.
    pub fn add_widget_at(
        &mut self,
        kind: WidgetKind,
        monitor: &MonitorKey,
        at: (f64, f64),
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (w, h) = kind.default_size();
        let (mw, mh) = (f64::from(monitor.width), f64::from(monitor.height));
        let rect = slipstream_config::LogicalRect::new(at.0, at.1, w, h).clamped_inside(mw, mh);
        let mut added = None;
        self.edit_profile(cx, |profile| {
            added = Some(profile.add_widget(kind, monitor.clone(), Some(rect)));
        });
        if let Some(id) = added.clone()
            && let Some(canvas) = self.canvases.iter().find(|c| &c.key == monitor)
        {
            let layer = canvas.view.read(cx).layer().clone();
            layer.update(cx, |layer, cx| layer.select(vec![id], cx));
        }
        added
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        if let Some(profile) = self.history.undo().cloned() {
            self.replace_active(profile, cx);
        }
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        if let Some(profile) = self.history.redo().cloned() {
            self.replace_active(profile, cx);
        }
    }

    fn replace_active(&mut self, profile: Profile, cx: &mut Context<Self>) {
        let ix = self.active_ix();
        if let Some(slot) = self.profiles.get_mut(ix) {
            *slot = profile;
        }
        self.schedule_save(cx);
        self.apply(cx);
    }

    /// Changes the config, applies it live and saves it (PLAT-22).
    pub fn update_config(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut AppConfig)) {
        let before = self.config.clone();
        f(&mut self.config);
        self.config.normalise();
        if self.config == before {
            return;
        }
        if self.config.general.autostart != before.general.autostart {
            self.sync_autostart(cx);
        }
        if self.config.general.safe_mode != before.general.safe_mode {
            self.safe_mode = self.config.general.safe_mode;
        }
        let update = (
            self.config.general.update_check,
            self.config.general.update_channel,
        );
        if update != (before.general.update_check, before.general.update_channel) {
            // Turned on, or switched channel (PKG-03): check again.
            if !matches!(self.update, UpdateState::Checking) {
                self.update = UpdateState::Idle;
            }
            self.update_due = true;
            self.maybe_check_updates(cx);
        }
        self.schedule_save(cx);
        self.apply(cx);
    }

    /// Changes the active profile's theme override (or clears it).
    pub fn set_theme_override(&mut self, theme: Option<Theme>, cx: &mut Context<Self>) {
        self.edit_profile(cx, |profile| profile.theme_override = theme);
    }

    fn sync_autostart(&mut self, cx: &mut Context<Self>) {
        let enabled = self.config.general.autostart;
        let result = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| {
                slipstream_win::set_autostart(enabled, &exe).map_err(|e| e.to_string())
            });
        if let Err(error) = result {
            tracing::warn!(%error, "could not change autostart");
            self.notify_user(format!("Could not change start with Windows: {error}"), cx);
        }
    }

    pub fn set_editing(&mut self, editing: bool, cx: &mut Context<Self>) {
        if editing == self.editing {
            return;
        }
        self.editing = editing;
        if editing {
            self.foreground_before_edit = slipstream_win::foreground_window();
            // EDIT-05: with no sim running, widgets show sample data so the
            // layout can be built before a session.
            if self.status.connection == Connection::Waiting && self.replay_path.is_none() {
                self.use_mock(cx);
                self.sample_for_edit = true;
            }
        } else {
            self.save_now(cx);
            if self.sample_for_edit {
                self.use_live(cx);
            }
        }
        self.apply(cx);
        self.style_canvases(cx);
        if !editing
            && let Some(previous) = self.foreground_before_edit.take()
            && let Err(error) = slipstream_win::restore_foreground(previous)
        {
            tracing::debug!(%error, "could not give the foreground back after edit mode");
        }
    }

    pub fn toggle_editing(&mut self, cx: &mut Context<Self>) {
        self.set_editing(!self.editing, cx);
    }

    pub fn toggle_overlays(&mut self, cx: &mut Context<Self>) {
        self.overlays_visible = !self.overlays_visible;
        if !self.overlays_visible && self.editing {
            // Leave edit mode properly: it saves, goes back from sample data
            // to the live sim and returns the foreground. It applies too.
            self.set_editing(false, cx);
            return;
        }
        self.apply(cx);
        self.style_canvases(cx);
    }

    pub fn set_safe_mode(&mut self, safe: bool, cx: &mut Context<Self>) {
        self.safe_mode = safe;
        if !safe && self.config.general.safe_mode {
            self.update_config(cx, |c| c.general.safe_mode = false);
        }
        self.apply(cx);
    }

    pub fn switch_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(profile) = self
            .profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        // save_now writes only the active profile: flush a pending save of
        // the current one before it stops being active.
        if self.save_task.is_some() {
            self.save_now(cx);
        }
        self.history = History::new(profile.clone());
        self.update_config(cx, |c| c.active_profile = profile.name);
        self.apply(cx);
    }

    pub fn cycle_profile(&mut self, cx: &mut Context<Self>) {
        if self.profiles.is_empty() {
            return;
        }
        let next = (self.active_ix() + 1) % self.profiles.len();
        let name = self.profiles[next].name.clone();
        self.switch_profile(&name, cx);
    }

    /// Toggles one widget, for its hotkey (PLAT-30).
    pub fn toggle_widget(&mut self, id: &str, cx: &mut Context<Self>) {
        self.edit_widget(id, cx, |w| w.enabled = !w.enabled);
    }

    // ----- Profiles (PLAT-20, EDIT-10) -----

    fn report<T>(
        &mut self,
        what: &str,
        result: Result<T, slipstream_config::ConfigError>,
        cx: &mut Context<Self>,
    ) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                tracing::warn!(%error, "{what} failed");
                self.notify_user(format!("{what} failed: {error}"), cx);
                None
            }
        }
    }

    fn reload_profiles(&mut self, cx: &mut Context<Self>) {
        let Some(store) = &self.store else {
            return;
        };
        let loaded = store.load_profiles();
        if let Some(loaded) = self.report("Loading profiles", loaded, cx) {
            self.profiles = loaded.value;
            // An imported profile or shared layout names the monitors of the
            // PC it came from; canvases match monitors exactly, so without
            // this its widgets would show on no screen (PLAT-15).
            self.recover_layouts();
        }
    }

    /// Moves widgets of every profile off monitors that are not connected,
    /// onto the main screen (PLAT-13, PLAT-15).
    fn recover_layouts(&mut self) {
        let keys: Vec<MonitorKey> = self.screens.iter().map(|s| s.key.clone()).collect();
        let Some(primary) = keys.first().cloned() else {
            return;
        };
        for profile in &mut self.profiles {
            let moved = recover_layout(&mut profile.widgets, &keys, &primary);
            if !moved.is_empty() {
                tracing::info!(
                    profile_widgets = moved.len(),
                    "moved widgets from a missing monitor"
                );
            }
        }
    }

    /// Creates an empty profile, or a copy of the active one.
    pub fn create_profile(&mut self, name: &str, copy_active: bool, cx: &mut Context<Self>) {
        let name = match slipstream_config::validate_profile_name(name) {
            Ok(name) => name,
            Err(error) => {
                self.notify_user(format!("Cannot use that name: {error}"), cx);
                return;
            }
        };
        if self
            .profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&name))
        {
            self.notify_user(format!("A profile named \"{name}\" already exists."), cx);
            return;
        }
        let mut profile = if copy_active {
            self.active().cloned().unwrap_or_default()
        } else {
            Profile::default()
        };
        profile.name = name.clone();
        if let Some(store) = &self.store {
            let result = store.create_profile(&profile);
            if self.report("Creating the profile", result, cx).is_none() {
                return;
            }
        }
        self.profiles.push(profile);
        self.switch_profile(&name, cx);
    }

    pub fn rename_active(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(old) = self.active().map(|p| p.name.clone()) else {
            return;
        };
        let name = match slipstream_config::validate_profile_name(name) {
            Ok(name) => name,
            Err(error) => {
                self.notify_user(format!("Cannot use that name: {error}"), cx);
                return;
            }
        };
        self.save_now(cx);
        if let Some(store) = &self.store {
            let result = store.rename_profile(&old, &name);
            if self.report("Renaming the profile", result, cx).is_none() {
                return;
            }
        }
        let ix = self.active_ix();
        self.profiles[ix].name = name.clone();
        self.history = History::new(self.profiles[ix].clone());
        self.update_config(cx, |c| {
            if c.stream
                .profile
                .as_ref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&old))
            {
                c.stream.profile = Some(name.clone());
            }
            // The store renamed the rules on disk; keep memory in step so the
            // next save does not write the old name back.
            for rule in &mut c.auto_switch {
                if rule.profile.eq_ignore_ascii_case(&old) {
                    rule.profile = name.clone();
                }
            }
            c.active_profile = name;
        });
    }

    pub fn delete_profile(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.profiles.len() <= 1 {
            self.notify_user("Keep at least one profile.", cx);
            return;
        }
        if let Some(store) = &self.store {
            let result = store.delete_profile(name);
            if self.report("Deleting the profile", result, cx).is_none() {
                return;
            }
        }
        self.profiles.retain(|p| !p.name.eq_ignore_ascii_case(name));
        let streamed = self
            .config
            .stream
            .profile
            .as_ref()
            .is_some_and(|p| p.eq_ignore_ascii_case(name));
        let has_rules = self
            .config
            .auto_switch
            .iter()
            .any(|rule| rule.profile.eq_ignore_ascii_case(name));
        if streamed || has_rules {
            // The store dropped the rules on disk; keep memory in step so the
            // next save does not write them back.
            self.update_config(cx, |c| {
                if streamed {
                    c.stream.profile = None;
                }
                c.auto_switch
                    .retain(|rule| !rule.profile.eq_ignore_ascii_case(name));
            });
        }
        if name.eq_ignore_ascii_case(&self.config.active_profile)
            && let Some(first) = self.profiles.first().map(|p| p.name.clone())
        {
            self.switch_profile(&first, cx);
        }
        cx.notify();
    }

    /// Imports a profile (`.toml`) or a shared layout (`.slip.toml`).
    pub fn import(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(store) = &self.store else {
            self.notify_user("Importing needs a writable settings folder.", cx);
            return;
        };
        let is_layout = path.file_name().is_some_and(|n| {
            n.to_string_lossy()
                .ends_with(slipstream_config::LAYOUT_EXTENSION)
        });
        let result = if is_layout {
            store.import_layout(path)
        } else {
            store.import_profile(path)
        };
        if let Some(profile) = self.report("Importing", result, cx) {
            self.reload_profiles(cx);
            self.switch_profile(&profile.name, cx);
        }
    }

    /// Exports the active profile as a profile file or a shared layout.
    pub fn export(&mut self, path: &Path, as_layout: bool, cx: &mut Context<Self>) {
        self.save_now(cx);
        let (Some(store), Some(name)) = (&self.store, self.active().map(|p| p.name.clone())) else {
            return;
        };
        let result = if as_layout {
            store.export_layout(&name, &self.config.theme, path)
        } else {
            store.export_profile(&name, path)
        };
        if self.report("Exporting", result, cx).is_some() {
            self.notify_user(format!("Exported \"{name}\"."), cx);
        }
    }

    // ----- Telemetry source (PLAT-34) -----

    pub fn open_replay(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(service) = &self.service {
            service.send(ServiceCommand::SetSource(SourceRequest::Replay(
                path.clone(),
            )));
        }
        self.sample_for_edit = false;
        self.replay_path = Some(path);
        cx.notify();
    }

    pub fn use_live(&mut self, cx: &mut Context<Self>) {
        self.sample_for_edit = false;
        if let Some(service) = &self.service {
            service.send(ServiceCommand::SetSource(SourceRequest::Live));
        }
        self.replay_path = None;
        cx.notify();
    }

    pub fn use_mock(&mut self, cx: &mut Context<Self>) {
        self.sample_for_edit = false;
        if let Some(service) = &self.service {
            service.send(ServiceCommand::SetSource(SourceRequest::Mock));
        }
        self.replay_path = None;
        cx.notify();
    }

    pub fn replay(&self, command: ReplayCommand) {
        if let Some(service) = &self.service {
            service.send(ServiceCommand::Replay(command));
        }
    }

    // ----- Saving -----

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |c, cx| c.save_now(cx));
        }));
        cx.notify();
    }

    /// Writes the config and the active profile now.
    pub fn save_now(&mut self, cx: &mut Context<Self>) {
        self.save_task = None;
        let Some(store) = &self.store else {
            return;
        };
        let mut errors = Vec::new();
        if let Err(error) = store.save_config(&self.config) {
            errors.push(error.to_string());
        }
        if let Some(profile) = self.profiles.get(self.active_ix())
            && let Err(error) = store.save_profile(profile)
        {
            errors.push(error.to_string());
        }
        for error in errors {
            tracing::error!(%error, "could not save settings");
            self.notify_user(format!("Could not save settings: {error}"), cx);
        }
    }

    /// Saves and closes every window before quitting.
    pub fn shutdown(&mut self, cx: &mut Context<Self>) {
        self.save_now(cx);
        if let Some(service) = &self.service {
            service.send(ServiceCommand::Shutdown);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Collects what the fmt layer writes, so a test can read the log text.
    #[derive(Clone, Default)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for LogBuffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .map_err(|_| io::Error::other("log buffer poisoned"))?
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Loads `config.toml` with `text` in it the way start-up does, and returns
    /// everything the load and its notices wrote to the log.
    fn log_of_loading_config(name: &str, text: &str) -> String {
        let root =
            std::env::temp_dir().join(format!("slipstream-app-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = ConfigStore::open(&root).unwrap();
        std::fs::write(store.config_path(), text).unwrap();

        let buffer = LogBuffer::default();
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let loaded = store.load_config().unwrap();
            assert!(!loaded.notices.is_empty(), "the file should be rejected");
            for notice in &loaded.notices {
                describe_notice(notice, &loaded.value);
            }
        });
        let _ = std::fs::remove_dir_all(&root);
        let bytes = buffer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    // NFR-24: a parser error quotes the line it failed on.
    #[test]
    fn syntax_error_on_the_friends_line_keeps_customer_ids_out_of_the_log() {
        let log = log_of_loading_config(
            "friends-syntax",
            "schema_version = 2\nfriends = [\"424242\", \"515151\"\n",
        );
        assert!(log.contains("settings reset to defaults"), "{log}");
        assert!(!log.contains("424242") && !log.contains("515151"), "{log}");
    }

    // NFR-24: a type error quotes the value it rejected.
    #[test]
    fn type_error_in_friends_keeps_customer_ids_out_of_the_log() {
        let log = log_of_loading_config("friends-type", "schema_version = 2\nfriends = [424242]\n");
        assert!(log.contains("settings reset to defaults"), "{log}");
        assert!(!log.contains("424242"), "{log}");
    }
}
