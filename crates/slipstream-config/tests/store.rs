//! ConfigStore behaviour against a real (temporary) directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use slipstream_config::{
    AppConfig, AutoSwitchRule, CURRENT_SCHEMA_VERSION, ConfigError, ConfigStore, LoadNotice,
    MAX_BACKUPS, MonitorKey, Profile, SessionKind, SharedLayout, Theme, WidgetKind,
    profile_from_toml, profile_to_toml,
};

/// A unique directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "slipstream-config-test-{}-{name}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn monitor() -> MonitorKey {
    MonitorKey::new(r"\\.\DISPLAY1", 2560, 1440)
}

#[expect(clippy::unwrap_used, reason = "test helper")]
fn store(dir: &TempDir) -> ConfigStore {
    ConfigStore::open(dir.path()).unwrap()
}

fn config_named(profile: &str) -> AppConfig {
    let mut config = AppConfig::default();
    config.active_profile = profile.to_owned();
    config
}

// ---------------------------------------------------------------------------------------------
// Round-trips
// ---------------------------------------------------------------------------------------------

#[test]
fn default_config_round_trips_through_toml() {
    let config = AppConfig::default();
    let text = toml::to_string(&config).unwrap();
    assert_eq!(toml::from_str::<AppConfig>(&text).unwrap(), config);
}

#[test]
fn customised_config_round_trips_through_store() {
    let dir = TempDir::new("config-rt");
    let store = store(&dir);
    let mut config = config_named("Sprint");
    config.friends = vec!["123456".to_owned()];
    config.units = slipstream_config::Units::imperial();
    config.theme.font_scale = 1.5;
    config.theme.accent = "#FF0000".parse().unwrap();
    config
        .hotkeys
        .widgets
        .insert("standings-1".to_owned(), "Ctrl+1".to_owned());
    config.auto_switch = vec![
        AutoSwitchRule::new("Sprint")
            .with_session(SessionKind::Race)
            .with_car("mx5 mx52016"),
    ];
    store.save_config(&config).unwrap();
    let loaded = store.load_config().unwrap();
    assert_eq!(loaded.value, config);
    assert!(loaded.notices.is_empty());
}

#[test]
fn presets_round_trip_through_toml() {
    for profile in Profile::presets(&monitor()) {
        let text = profile_to_toml(&profile).unwrap();
        assert_eq!(profile_from_toml(&text).unwrap(), profile);
    }
}

#[test]
fn broadcast_preset_toml_snapshot() {
    let text = profile_to_toml(&Profile::broadcast(&monitor())).unwrap();
    insta::assert_snapshot!("broadcast_preset", text);
}

#[test]
fn default_config_toml_snapshot() {
    insta::assert_snapshot!(
        "default_config",
        toml::to_string(&AppConfig::default()).unwrap()
    );
}

#[test]
fn missing_config_gives_defaults_without_notice() {
    let dir = TempDir::new("missing");
    let loaded = store(&dir).load_config().unwrap();
    assert_eq!(loaded.value, AppConfig::default());
    assert!(loaded.notices.is_empty());
}

#[test]
fn out_of_range_theme_is_clamped_on_load() {
    let dir = TempDir::new("clamp");
    let store = store(&dir);
    fs::write(
        store.config_path(),
        "schema_version = 2\n[theme]\nfont_scale = 9.0\nbackground_opacity = nan\n",
    )
    .unwrap();
    let theme = store.load_config().unwrap().value.theme;
    assert_eq!(theme.font_scale, 2.0);
    assert_eq!(
        theme.background_opacity,
        Theme::default().background_opacity
    );
}

// ---------------------------------------------------------------------------------------------
// Backups and corruption (PLAT-26, NFR-13)
// ---------------------------------------------------------------------------------------------

#[test]
fn backup_rotation_keeps_five() {
    let dir = TempDir::new("rotate");
    let store = store(&dir);
    for i in 0..9 {
        store.save_config(&config_named(&format!("p{i}"))).unwrap();
    }
    let backups: Vec<_> = fs::read_dir(store.backups_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(backups.len(), MAX_BACKUPS, "{backups:?}");
    // Backup 1 is the previous save (p7), backup 5 the oldest kept (p3).
    let newest = fs::read_to_string(store.backup_path("config", 1)).unwrap();
    let oldest = fs::read_to_string(store.backup_path("config", 5)).unwrap();
    assert!(newest.contains("\"p7\""), "{newest}");
    assert!(oldest.contains("\"p3\""), "{oldest}");
}

#[test]
fn unchanged_save_does_not_rotate() {
    let dir = TempDir::new("unchanged");
    let store = store(&dir);
    let config = config_named("A");
    store.save_config(&config).unwrap();
    store.save_config(&config).unwrap();
    assert!(!store.backup_path("config", 1).exists());
}

#[test]
fn corrupt_config_falls_back_to_newest_good_backup() {
    let dir = TempDir::new("corrupt");
    let store = store(&dir);
    store.save_config(&config_named("first")).unwrap();
    store.save_config(&config_named("second")).unwrap();
    store.save_config(&config_named("third")).unwrap();
    // Make backup 1 bad too, so recovery has to skip it.
    fs::write(store.backup_path("config", 1), "not = [valid").unwrap();
    fs::write(store.config_path(), "garbage ][").unwrap();

    let loaded = store.load_config().unwrap();
    assert_eq!(loaded.value.active_profile, "first");
    let [LoadNotice::RecoveredFromBackup { path, corrupt, .. }] = loaded.notices.as_slice() else {
        panic!("unexpected notices: {:?}", loaded.notices);
    };
    assert_eq!(*path, store.backup_path("config", 2));
    assert_eq!(fs::read_to_string(corrupt).unwrap(), "garbage ][");
    // The restored file is back in place and loads cleanly.
    let again = store.load_config().unwrap();
    assert_eq!(again.value.active_profile, "first");
    assert!(again.notices.is_empty());
}

#[test]
fn invalid_colour_counts_as_corruption() {
    let dir = TempDir::new("bad-colour");
    let store = store(&dir);
    store.save_config(&config_named("good")).unwrap();
    store.save_config(&config_named("newer")).unwrap();
    fs::write(
        store.config_path(),
        "schema_version = 2\n[theme]\naccent = \"blue\"\n",
    )
    .unwrap();
    let loaded = store.load_config().unwrap();
    assert_eq!(loaded.value.active_profile, "good");
    assert!(matches!(
        loaded.notices.as_slice(),
        [LoadNotice::RecoveredFromBackup { reason, .. }] if reason.contains("blue")
    ));
}

#[test]
fn corrupt_config_without_backups_resets_to_defaults() {
    let dir = TempDir::new("reset");
    let store = store(&dir);
    fs::write(store.config_path(), "\u{0}\u{1}binary").unwrap();
    let loaded = store.load_config().unwrap();
    assert_eq!(loaded.value, AppConfig::default());
    assert!(matches!(
        loaded.notices.as_slice(),
        [LoadNotice::ResetToDefaults { .. }]
    ));
}

#[test]
fn future_schema_is_treated_as_corrupt() {
    let dir = TempDir::new("future");
    let store = store(&dir);
    store.save_config(&config_named("old-good")).unwrap();
    store.save_config(&config_named("x")).unwrap();
    fs::write(store.config_path(), "schema_version = 99\n").unwrap();
    let loaded = store.load_config().unwrap();
    assert_eq!(loaded.value.active_profile, "old-good");
}

#[test]
fn v0_config_file_is_migrated_and_resaved() {
    let dir = TempDir::new("migrate");
    let store = store(&dir);
    let v0 = "active_profile = \"Legacy\"\nunits = \"imperial\"\n[theme]\nopacity = 0.4\n";
    fs::write(store.config_path(), v0).unwrap();

    let loaded = store.load_config().unwrap();
    assert_eq!(loaded.value.active_profile, "Legacy");
    assert_eq!(loaded.value.theme.background_opacity, 0.4);
    assert_eq!(
        loaded.notices,
        [LoadNotice::Migrated {
            path: store.config_path(),
            from: 0,
            to: CURRENT_SCHEMA_VERSION
        }]
    );
    let saved = fs::read_to_string(store.config_path()).unwrap();
    assert!(
        saved.starts_with(&format!("schema_version = {CURRENT_SCHEMA_VERSION}")),
        "{saved}"
    );
    assert_eq!(
        fs::read_to_string(store.backup_path("config", 1)).unwrap(),
        v0
    );
    assert!(store.load_config().unwrap().notices.is_empty());
}

#[test]
fn corrupt_profile_recovers_from_backup() {
    let dir = TempDir::new("profile-corrupt");
    let store = store(&dir);
    let mut profile = Profile::minimal(&monitor());
    store.save_profile(&profile).unwrap();
    profile.add_widget(WidgetKind::Flags, monitor(), None);
    store.save_profile(&profile).unwrap();
    fs::write(store.profile_path("Minimal"), "[[[").unwrap();

    let loaded = store.load_profiles().unwrap();
    assert_eq!(loaded.value, [Profile::minimal(&monitor())]);
    assert!(matches!(
        loaded.notices.as_slice(),
        [LoadNotice::RecoveredFromBackup { .. }]
    ));
}

#[test]
fn unrecoverable_profile_is_dropped_with_notice() {
    let dir = TempDir::new("profile-drop");
    let store = store(&dir);
    store.save_profile(&Profile::minimal(&monitor())).unwrap();
    fs::write(store.profiles_dir().join("broken.toml"), "[[[").unwrap();
    let loaded = store.load_profiles().unwrap();
    assert_eq!(loaded.value.len(), 1);
    assert!(matches!(
        loaded.notices.as_slice(),
        [LoadNotice::ProfileDropped { .. }]
    ));
}

// ---------------------------------------------------------------------------------------------
// Profile operations (PLAT-20)
// ---------------------------------------------------------------------------------------------

#[test]
fn ensure_profiles_creates_presets_once() {
    let dir = TempDir::new("ensure");
    let store = store(&dir);
    let names: Vec<_> = store
        .ensure_profiles(&monitor())
        .unwrap()
        .value
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["Broadcast", "Minimal", "Endurance"]);
    let loaded: Vec<_> = store
        .load_profiles()
        .unwrap()
        .value
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(loaded, ["Broadcast", "Endurance", "Minimal"]);
}

#[test]
fn profile_file_named_in_another_case_survives_loading() {
    let dir = TempDir::new("case");
    let store = store(&dir);
    let profile = Profile::presets(&monitor()).remove(0);
    let upper = store.profiles_dir().join("BROADCAST.toml");
    fs::create_dir_all(store.profiles_dir()).unwrap();
    fs::write(&upper, profile_to_toml(&profile).unwrap()).unwrap();

    let first = store.load_profiles().unwrap().value;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0], profile);
    // The file is still there (now under its canonical name) on the next load.
    let again = store.load_profiles().unwrap().value;
    assert_eq!(again, first);
    assert!(store.profile_path(&profile.name).exists());
}

#[test]
fn copied_profile_file_does_not_overwrite_the_original() {
    let dir = TempDir::new("copy");
    let store = store(&dir);
    let original = Profile::presets(&monitor()).remove(0);
    store.save_profile(&original).unwrap();
    let mut copy = original.clone();
    copy.widgets.clear();
    // Sorts before `broadcast.toml`, so it is read first.
    fs::write(
        store.profiles_dir().join("broadcast - Copy.toml"),
        profile_to_toml(&copy).unwrap(),
    )
    .unwrap();

    let loaded = store.load_profiles().unwrap().value;
    let kept = loaded.iter().find(|p| p.name == original.name).unwrap();
    assert_eq!(kept, &original);
    let renamed = loaded
        .iter()
        .find(|p| p.name == format!("{} (2)", original.name))
        .unwrap();
    assert!(renamed.widgets.is_empty());
    assert_eq!(store.load_profiles().unwrap().value, loaded);
}

#[test]
fn create_rejects_duplicate_names() {
    let dir = TempDir::new("create");
    let store = store(&dir);
    store.create_profile(&Profile::new("Sprint")).unwrap();
    assert!(matches!(
        store.create_profile(&Profile::new("sprint")),
        Err(ConfigError::ProfileExists(_))
    ));
    assert!(matches!(
        store.create_profile(&Profile::new("  ")),
        Err(ConfigError::InvalidProfileName { .. })
    ));
}

#[test]
fn clone_copies_widgets_under_a_new_name() {
    let dir = TempDir::new("clone");
    let store = store(&dir);
    store.save_profile(&Profile::broadcast(&monitor())).unwrap();
    let copy = store.clone_profile("Broadcast", "Broadcast copy").unwrap();
    assert_eq!(copy.widgets, Profile::broadcast(&monitor()).widgets);
    assert_eq!(store.load_profile("Broadcast copy").unwrap().value, copy);
    assert!(matches!(
        store.clone_profile("Nope", "X"),
        Err(ConfigError::ProfileNotFound(_))
    ));
}

#[test]
fn rename_moves_file_and_updates_config_references() {
    let dir = TempDir::new("rename");
    let store = store(&dir);
    store.save_profile(&Profile::new("Sprint")).unwrap();
    store.save_profile(&Profile::new("Other")).unwrap();
    let mut config = config_named("Sprint");
    config.auto_switch = vec![AutoSwitchRule::new("Sprint").with_session(SessionKind::Race)];
    store.save_config(&config).unwrap();

    store.rename_profile("Sprint", "Sprint 2026").unwrap();
    assert!(!store.profile_path("Sprint").exists());
    assert_eq!(
        store.load_profile("Sprint 2026").unwrap().value.name,
        "Sprint 2026"
    );
    let config = store.load_config().unwrap().value;
    assert_eq!(config.active_profile, "Sprint 2026");
    assert_eq!(config.auto_switch[0].profile, "Sprint 2026");
    assert!(matches!(
        store.rename_profile("Sprint 2026", "other"),
        Err(ConfigError::ProfileExists(_))
    ));
}

#[test]
fn rename_can_change_only_case() {
    let dir = TempDir::new("rename-case");
    let store = store(&dir);
    store.save_profile(&Profile::new("sprint")).unwrap();
    store.rename_profile("sprint", "Sprint").unwrap();
    assert_eq!(store.load_profile("Sprint").unwrap().value.name, "Sprint");
}

#[test]
fn delete_refuses_the_last_profile_and_updates_active() {
    let dir = TempDir::new("delete");
    let store = store(&dir);
    store.save_profile(&Profile::new("A")).unwrap();
    store.save_profile(&Profile::new("B")).unwrap();
    let mut config = config_named("B");
    config.auto_switch = vec![AutoSwitchRule::new("B")];
    store.save_config(&config).unwrap();

    store.delete_profile("B").unwrap();
    let config = store.load_config().unwrap().value;
    assert_eq!(config.active_profile, "A");
    assert!(config.auto_switch.is_empty());
    assert!(store.backups_dir().join("profile-b-deleted.toml").exists());
    assert!(matches!(
        store.delete_profile("A"),
        Err(ConfigError::LastProfile)
    ));
    assert!(matches!(
        store.delete_profile("B"),
        Err(ConfigError::ProfileNotFound(_))
    ));
}

#[test]
fn export_and_import_profile_file() {
    let dir = TempDir::new("export");
    let store = store(&dir);
    store.save_profile(&Profile::endurance(&monitor())).unwrap();
    let file = dir.path().join("shared-endurance.toml");
    store.export_profile("Endurance", &file).unwrap();

    let imported = store.import_profile(&file).unwrap();
    assert_eq!(imported.name, "Endurance (2)");
    assert_eq!(imported.widgets, Profile::endurance(&monitor()).widgets);
    assert_eq!(store.load_profiles().unwrap().value.len(), 2);
}

#[test]
fn import_rejects_garbage() {
    let dir = TempDir::new("import-bad");
    let store = store(&dir);
    let file = dir.path().join("bad.toml");
    fs::write(&file, "widgets = 3").unwrap();
    assert!(matches!(
        store.import_profile(&file),
        Err(ConfigError::Malformed(_))
    ));
}

// ---------------------------------------------------------------------------------------------
// Layout share (EDIT-10)
// ---------------------------------------------------------------------------------------------

#[test]
fn layout_share_round_trips_profile_ddus_and_theme() {
    let dir = TempDir::new("layout");
    let store = store(&dir);
    let mut profile = Profile::broadcast(&monitor());
    let ddu: toml::Table = toml::from_str("name = \"My DDU\"\nrows = 2\ncolumns = 3\n").unwrap();
    profile.ddus.push(ddu);
    store.save_profile(&profile).unwrap();
    let mut theme = Theme::default();
    theme.font_scale = 1.25;
    let file = dir.path().join("broadcast.slip.toml");
    store.export_layout("Broadcast", &theme, &file).unwrap();

    let imported = store.import_layout(&file).unwrap();
    assert_eq!(imported.name, "Broadcast (2)");
    assert_eq!(imported.ddus, profile.ddus);
    assert_eq!(imported.widgets, profile.widgets);
    assert_eq!(imported.theme_override, Some(theme));
}

#[test]
fn layout_import_rejects_plain_profiles() {
    let text = profile_to_toml(&Profile::minimal(&monitor())).unwrap();
    assert!(matches!(
        SharedLayout::from_toml_str(&text),
        Err(ConfigError::NotALayout)
    ));
}

#[test]
fn layout_uses_profile_theme_override_when_present() {
    let mut profile = Profile::minimal(&monitor());
    let mut own = Theme::default();
    own.corner_radius = 0.0;
    profile.theme_override = Some(own);
    let layout = SharedLayout::from_profile(&profile, &Theme::default());
    let text = layout.to_toml_string().unwrap();
    let parsed = SharedLayout::from_toml_str(&text).unwrap();
    assert_eq!(parsed.theme, own);
    assert_eq!(parsed, layout);
}
