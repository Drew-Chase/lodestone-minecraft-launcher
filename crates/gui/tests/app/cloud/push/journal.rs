use crate::app::cloud::push::Kind;
use lodestone_api::model::Loader;

use std::path::PathBuf;

use super::*;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-push-journal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the scratch folder");
    dir
}

fn target() -> Target {
    Target {
        cloud_id: 7,
        base_version_id: None,
        device_id: None,
        minecraft_version: "1.21.1".into(),
        loader: Loader::Vanilla,
        loader_version: None,
        message: None,
        kind: Kind::Version,
    }
}

#[test]
fn a_journal_round_trips_and_is_removed() {
    let dir = scratch("round-trip");
    assert_eq!(load(&dir), None);
    let journal = Journal::new("0123".into(), 1_800_000_000, "d1".into(), target());
    save(&dir, &journal).unwrap();
    assert!(path(&dir).ends_with(".lodestone/sync-push.json"));
    assert_eq!(load(&dir), Some(journal));
    remove(&dir);
    assert_eq!(load(&dir), None);
    remove(&dir);
}

#[test]
fn an_unreadable_or_other_format_journal_is_ignored() {
    let dir = scratch("unreadable");
    std::fs::create_dir_all(dir.join(".lodestone")).unwrap();
    std::fs::write(path(&dir), "not json").unwrap();
    assert_eq!(load(&dir), None);
    let mut journal = Journal::new("0123".into(), 1, "d".into(), target());
    journal.format = 9;
    save(&dir, &journal).unwrap();
    assert_eq!(load(&dir), None);
}

#[test]
fn api_times_read_as_unix_seconds() {
    assert_eq!(unix_time("2026-12-14T21:00:00+00:00"), Some(1_797_282_000));
    assert_eq!(unix_time("never"), None);
}
