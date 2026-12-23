use super::*;
use crate::app::install::migrate::plan::{Found, Group, Reason};
use crate::app::pages::instance::files::ModFile;
use crate::app::pages::library::instance::fixture;

fn latest() -> Latest {
    Latest {
        release: "26.4".to_string(),
        snapshot: "26w50a".to_string(),
        ids: ["26w50a", "26.4", "26w40a", "26.3", "b1.7"].map(str::to_string).to_vec(),
    }
}

fn following(channel: Channel, version: &str) -> (Following, Instance) {
    let mut instance = fixture("i", "Survival", Loader::Fabric);
    instance.mc_version = version.to_string();
    instance.source_project_id = None;
    instance.settings.follow = Some(Follow {
        channel,
        unready: Unready::Wait,
    });
    let following = Following {
        latest: Some(latest()),
        ..Following::default()
    };
    (following, instance)
}

fn found(id: &str, enabled: bool, group: Group) -> Found {
    Found {
        file: ModFile {
            file_name: format!("{id}.jar"),
            enabled,
            name: id.to_string(),
            author: None,
            version: None,
            id: Some(id.to_string()),
            dependencies: Vec::new(),
            icon: None,
        },
        record: None,
        projects: Vec::new(),
        group,
        update: None,
    }
}

fn target() -> Game {
    Game {
        minecraft_version: "26.4".to_string(),
        loader: Loader::Fabric,
        loader_version: Some("1".to_string()),
    }
}

#[test]
fn an_instance_only_moves_forward() {
    let latest = latest();
    assert_eq!(latest.next(Channel::Release, "26.3"), Some("26.4"));
    assert_eq!(latest.next(Channel::Snapshot, "26.4"), Some("26w50a"));
    assert_eq!(latest.next(Channel::Release, "26.4"), None);
    assert_eq!(latest.next(Channel::Release, "26w50a"), None, "the snapshot is newer than the release");
    assert_eq!(latest.next(Channel::Release, "unknown"), None);
}

#[test]
fn a_waiting_instance_rests_for_an_hour_and_a_failed_version_is_left() {
    let (mut following, instance) = following(Channel::Release, "26.3");
    let now = Instant::now();
    assert_eq!(following.due(&instance, now).as_deref(), Some("26.4"));
    following.waiting.insert("i".to_string(), ("26.4".to_string(), now));
    assert_eq!(following.due(&instance, now + Duration::from_secs(60)), None);
    assert_eq!(following.due(&instance, now + RESCAN_AFTER).as_deref(), Some("26.4"));
    following.waiting.insert("i".to_string(), ("26.3".to_string(), now));
    assert_eq!(following.due(&instance, now).as_deref(), Some("26.4"), "it waited for an older version");
    following.failed.insert("i".to_string(), "26.4".to_string());
    assert_eq!(following.due(&instance, now + RESCAN_AFTER), None);
}

#[test]
fn a_locked_or_modpack_instance_does_not_follow() {
    let (following, mut instance) = following(Channel::Release, "26.3");
    instance.locked = true;
    assert_eq!(following.due(&instance, Instant::now()), None);
    instance.locked = false;
    instance.source_project_id = Some("pack".to_string());
    assert_eq!(following.due(&instance, Instant::now()), None);
}

#[test]
fn a_move_by_hand_away_from_the_latest_ends_following() {
    let (following, mut instance) = following(Channel::Release, "26.4");
    following.keep_or_end(&mut instance);
    assert!(instance.settings.follow.is_some());
    instance.mc_version = "26.3".to_string();
    following.keep_or_end(&mut instance);
    assert!(instance.settings.follow.is_none());
}

#[test]
fn an_instance_waits_or_switches_mods_off_as_it_is_set() {
    let scan = Scan {
        mods: vec![
            found("a", true, Group::Ready),
            found("b", true, Group::Blocked),
            found("off", false, Group::Blocked),
        ],
        dependencies: Vec::new(),
    };
    assert!(matches!(settle(&scan, Unready::Wait, target()), Ready::Wait(1)));
    let Ready::Go { changes, disabled, .. } = settle(&scan, Unready::Disable, target()) else {
        panic!("the instance moves without the mod");
    };
    assert_eq!((changes.disable, disabled), (vec!["b.jar".to_string()], vec!["b".to_string()]));
}

#[test]
fn a_failed_lookup_waits_even_when_mods_may_be_switched_off() {
    let scan = Scan {
        mods: vec![found("a", true, Group::Undecided(Reason::LookupFailed))],
        dependencies: Vec::new(),
    };
    assert!(matches!(settle(&scan, Unready::Disable, target()), Ready::Wait(1)));
    assert!(
        matches!(settle(&Scan::default(), Unready::Wait, target()), Ready::Go { .. }),
        "no mods, nothing to wait for"
    );
}

#[test]
fn the_setting_is_kept_by_a_reset_and_reads_back() {
    let (_, mut instance) = following(Channel::Snapshot, "26.3");
    let before = instance.settings.inherited_count();
    instance.settings.reset();
    let json = serde_json::to_string(&instance.settings).expect("writes");
    let read: crate::app::launch_settings::InstanceSettings = serde_json::from_str(&json).expect("reads");
    assert_eq!(read.follow.map(|follow| follow.channel), Some(Channel::Snapshot));
    assert_eq!(read.inherited_count(), before);
}
