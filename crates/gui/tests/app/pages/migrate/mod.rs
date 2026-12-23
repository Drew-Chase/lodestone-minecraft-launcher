use super::*;
use crate::app::install::migrate::plan::{Found, Group};
use crate::app::pages::instance::files::ModFile;
use crate::app::pages::library::instance::fixture;

fn entry(id: &str, snapshot: bool) -> VersionEntry {
    VersionEntry {
        id: id.to_string(),
        snapshot,
    }
}

fn versions() -> Vec<VersionEntry> {
    vec![
        entry("26w50a", true),
        entry("26.4", false),
        entry("1.20.1", false),
        entry("1.19.2", false),
    ]
}

fn build(version: &str, stable: bool) -> LoaderVersion {
    LoaderVersion {
        version: version.to_string(),
        minecraft: Some("26.4".to_string()),
        changelog_url: None,
        stable,
    }
}

/// The wizard on a Fabric instance, on the newest release with a build picked.
fn state() -> State {
    let mut instance = fixture("i", "Survival", Loader::Fabric);
    instance.mc_version = "1.20.1".to_string();
    let mut state = State::new(instance, None, 1);
    state.set_versions(Ok(versions()));
    state.set_builds("26.4", Ok(vec![build("2-beta", false), build("1", true)]));
    state
}

fn blocked(name: &str) -> Found {
    Found {
        file: ModFile {
            file_name: format!("{name}.jar"),
            enabled: true,
            name: name.to_string(),
            author: None,
            version: None,
            id: None,
            dependencies: Vec::new(),
            icon: None,
        },
        record: None,
        projects: Vec::new(),
        group: Group::Blocked,
        update: None,
    }
}

fn scan(mods: Vec<Found>) -> Scan {
    Scan {
        mods,
        dependencies: Vec::new(),
    }
}

#[test]
fn it_opens_on_the_newest_release_and_its_newest_stable_build() {
    let target = state().target().expect("a target");
    assert_eq!((target.minecraft_version.as_str(), target.loader_version.as_deref()), ("26.4", Some("1")));
}

#[test]
fn a_snapshot_picked_before_it_opened_shows_the_snapshots() {
    let mut state = State::new(fixture("i", "S", Loader::Vanilla), Some("26w50a".to_string()), 1);
    state.set_versions(Ok(versions()));
    assert!(state.snapshots);
    assert_eq!(state.version(), Some("26w50a"));
}

#[test]
fn it_cannot_go_on_without_a_build_or_to_the_same_version() {
    let mut state = state();
    state.pick_version("1.20.1".to_string());
    state.set_builds("1.20.1", Ok(vec![build("1", true)]));
    assert!(state.begin_scan().is_none(), "the instance runs that version");
    state.pick_version("26.4".to_string());
    state.set_builds("26.4", Ok(Vec::new()));
    assert!(state.begin_scan().is_none(), "the loader has no build");
}

#[test]
fn builds_of_a_version_no_longer_picked_are_dropped() {
    let mut state = state();
    state.pick_version("1.19.2".to_string());
    state.set_builds("26.4", Ok(vec![build("9", true)]));
    assert!(state.target().is_none());
    assert!(state.is_older());
}

#[test]
fn a_scan_is_kept_until_the_target_changes() {
    let mut state = state();
    assert!(state.begin_scan().is_some());
    state.set_scan(state.generation, Ok(scan(vec![blocked("old")])));
    assert_eq!(state.step, Step::Mods);
    assert!(state.problems_only);
    state.previous();
    assert!(state.begin_scan().is_none(), "the same target");
    state.previous();
    state.pick_build("2-beta".to_string());
    let stale = state.generation;
    assert!(state.begin_scan().is_some());
    state.set_scan(stale, Ok(scan(Vec::new())));
    assert!(state.scan().is_none(), "an answer to the older scan is dropped");
}

#[test]
fn an_instance_with_no_mods_goes_straight_to_the_review_and_back() {
    let mut state = state();
    state.begin_scan();
    state.set_scan(state.generation, Ok(Scan::default()));
    assert_eq!(state.step, Step::Review);
    state.previous();
    assert_eq!(state.step, Step::Target);
}

#[test]
fn a_section_is_set_as_a_whole() {
    let mut state = state();
    state.begin_scan();
    state.set_scan(state.generation, Ok(scan(vec![blocked("a"), blocked("b")])));
    assert_eq!(state.changes().expect("defaults").disable.len(), 2);
    state.choose_all(Section::Blocked, Choice::Take);
    assert!(state.changes().expect("chosen").disable.is_empty());
}

#[test]
fn going_without_a_backup_has_to_be_accepted() {
    let mut state = state();
    state.begin_scan();
    state.set_scan(state.generation, Ok(Scan::default()));
    state.set_worlds(2);
    assert!(state.can_start() && state.backs_up());
    state.set_backup(false);
    assert!(!state.can_start());
    state.set_acknowledged(true);
    assert!(state.can_start() && !state.backs_up());
}
