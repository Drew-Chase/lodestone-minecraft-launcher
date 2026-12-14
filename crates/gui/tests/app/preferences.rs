use super::*;

fn temp_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lodestone-preferences-test-{tag}-{}.json", std::process::id()))
}

#[test]
fn preferences_round_trip() {
    let path = temp_path("round-trip");
    let preferences = Preferences {
        language: Some(String::from("ru_ru")),
        discover_source: Some(String::from("ftb")),
        ..Preferences::default()
    };
    Preferences::store_to(&path, &preferences).expect("store succeeds");
    assert_eq!(Preferences::load_from(&path), preferences);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_missing_file_loads_the_defaults() {
    assert_eq!(Preferences::load_from(&temp_path("missing")), Preferences::default());
}

#[test]
fn a_corrupt_file_loads_the_defaults() {
    let path = temp_path("corrupt");
    std::fs::write(&path, "{ not json").expect("write succeeds");
    assert_eq!(Preferences::load_from(&path), Preferences::default());
    std::fs::remove_file(&path).ok();
}

#[test]
fn an_unset_language_serializes_as_null() {
    let json = serde_json::to_string(&Preferences::default()).expect("serializes");
    assert!(
        json.starts_with("{\"language\":null,\"discover_source\":null,\"instance_defaults\":{"),
        "{json}"
    );
}

#[test]
fn a_file_without_the_discover_platform_still_loads() {
    let preferences: Preferences = serde_json::from_str("{\"language\":\"en_us\"}").expect("older files parse");
    assert_eq!(preferences.language.as_deref(), Some("en_us"));
    assert_eq!(preferences.discover_source, None);
}

#[test]
fn the_settings_values_sit_beside_the_language_in_the_file() {
    let json = serde_json::to_string(&Preferences::default()).expect("serializes");
    assert!(json.contains("\"startup_page\":\"library\""), "{json}");
    assert!(json.contains("\"auto_update\":true"), "{json}");
}

#[test]
fn a_file_from_before_the_settings_page_keeps_its_launch_defaults() {
    let preferences: Preferences = serde_json::from_str(r#"{"language":"en_us","instance_defaults":{"memory_mb":8192}}"#).expect("older files parse");
    assert_eq!(preferences.language.as_deref(), Some("en_us"));
    assert_eq!(preferences.settings.instance_defaults.memory_mb, 8192);
    assert!(preferences.settings.auto_update);
    assert_eq!(preferences.settings.network.concurrent_downloads, 64);
    assert_eq!(preferences.settings.network.timeout_secs, 30);
}

#[test]
fn removing_the_file_deletes_it_and_a_missing_file_is_not_an_error() {
    let path = temp_path("remove");
    Preferences::store_to(&path, &Preferences::default()).expect("store succeeds");
    Preferences::remove_from(&path).expect("removal succeeds");
    assert!(!path.exists());
    Preferences::remove_from(&path).expect("a missing file is not an error");
}

#[test]
fn the_news_startup_page_is_saved_by_its_name() {
    let preferences = Preferences {
        settings: SettingsValues {
            startup_page: StartupPage::News,
            ..SettingsValues::default()
        },
        ..Preferences::default()
    };
    let json = serde_json::to_string(&preferences).expect("serializes");
    assert!(json.contains("\"startup_page\":\"news\""), "{json}");
    let loaded: Preferences = serde_json::from_str(&json).expect("parses");
    assert_eq!(loaded.settings.startup_page, StartupPage::News);
}

#[test]
fn located_launcher_folders_round_trip_and_an_older_file_loads_without_them() {
    let path = temp_path("launcher-folders");
    let mut preferences = Preferences::default();
    preferences
        .launcher_folders
        .insert("atlauncher".to_string(), PathBuf::from("D:/Games/ATLauncher"));
    Preferences::store_to(&path, &preferences).expect("store succeeds");
    assert_eq!(Preferences::load_from(&path).launcher_folders, preferences.launcher_folders);
    std::fs::write(&path, r#"{"language":"en_us"}"#).expect("write succeeds");
    assert!(Preferences::load_from(&path).launcher_folders.is_empty());
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_chosen_data_folder_round_trips_and_the_default_is_left_out_of_the_file() {
    let path = temp_path("data-folder");
    let chosen = Preferences {
        data_folder: Some(PathBuf::from("/mnt/games/lodestone")),
        ..Preferences::default()
    };
    Preferences::store_to(&path, &chosen).expect("store succeeds");
    assert_eq!(Preferences::load_from(&path).data_folder, chosen.data_folder);
    std::fs::remove_file(&path).ok();

    let json = serde_json::to_string(&Preferences::default()).expect("serializes");
    assert!(!json.contains("data_folder"), "{json}");
}

#[test]
fn the_hero_rule_defaults_to_the_last_played_and_reads_its_snake_case_name() {
    assert_eq!(SettingsValues::default().hero, HeroRule::LastPlayed);
    let json = serde_json::to_string(&HeroRule::LastPlayedAndInstalled).expect("serializes");
    assert_eq!(json, "\"last_played_and_installed\"");
    let rule: HeroRule = serde_json::from_str("\"most_played\"").expect("deserializes");
    assert_eq!(rule, HeroRule::MostPlayed);
}

#[test]
fn the_setup_choice_and_the_folders_round_trip() {
    let path = temp_path("setup-folders");
    let preferences = Preferences {
        setup_finished: true,
        instances_folder: Some(PathBuf::from("/games/instances")),
        logs_folder: Some(PathBuf::from("/var/log/lodestone")),
        cache_folder: Some(PathBuf::from("/var/cache/lodestone")),
        ..Preferences::default()
    };
    Preferences::store_to(&path, &preferences).expect("store succeeds");
    assert_eq!(Preferences::load_from(&path), preferences);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_setup_choice_and_folders_at_their_defaults_stay_out_of_the_file() {
    let json = serde_json::to_string(&Preferences::default()).expect("serializes");
    assert!(!json.contains("setup_finished"), "{json}");
    assert!(!json.contains("instances_folder"), "{json}");
    assert!(!json.contains("logs_folder"), "{json}");
    assert!(!json.contains("cache_folder"), "{json}");
}

#[test]
fn the_window_state_round_trips_and_an_unsaved_window_stays_out_of_the_file() {
    let json = serde_json::to_string(&Preferences::default()).expect("serializes");
    assert!(!json.contains("\"window\":"), "{json}");

    let path = temp_path("window");
    let window = WindowState {
        maximized: true,
        width: 1600,
        height: 900,
        x: Some(-1920),
        y: Some(120),
    };
    let preferences = Preferences {
        window: Some(window),
        ..Preferences::default()
    };
    Preferences::store_to(&path, &preferences).expect("store succeeds");
    assert_eq!(Preferences::load_from(&path).window, Some(window));
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_window_state_without_a_place_keeps_the_size() {
    let preferences: Preferences = serde_json::from_str(r#"{"window":{"maximized":false,"width":1000,"height":700}}"#).expect("parses");
    let window = preferences.window.expect("the window is read");
    assert_eq!((window.width, window.height, window.x, window.y), (1000, 700, None, None));
}

#[test]
fn a_file_from_before_the_setup_wizard_has_not_finished_it() {
    let preferences: Preferences = serde_json::from_str(r#"{"language":"en_us"}"#).expect("older files parse");
    assert!(!preferences.setup_finished);
    assert_eq!(preferences.instances_folder, None);
}

#[test]
fn the_present_mode_is_saved_under_advanced_and_an_older_file_takes_automatic() {
    let older: Preferences = serde_json::from_str(r#"{"language":"en_us"}"#).expect("older files parse");
    assert_eq!(older.settings.advanced.present_mode, PresentMode::Automatic);

    let mut preferences = Preferences::default();
    preferences.settings.advanced.present_mode = PresentMode::FifoRelaxed;
    let json = serde_json::to_string(&preferences).expect("serializes");
    assert!(json.contains(r#""advanced":{"present_mode":"fifo_relaxed"}"#), "{json}");
    let loaded: Preferences = serde_json::from_str(&json).expect("parses");
    assert_eq!(loaded.settings.advanced.present_mode, PresentMode::FifoRelaxed);
}
