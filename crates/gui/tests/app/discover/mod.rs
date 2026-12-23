use lodestone_platforms::{Channel, ContentType, ContentVersion};

use super::pick_version;

fn version(number: &str, channel: Option<Channel>, minecraft: &str) -> ContentVersion {
    ContentVersion {
        id: number.to_string(),
        project_id: Some("pack".to_string()),
        name: Some(number.to_string()),
        version_number: number.to_string(),
        content_type: ContentType::Modpack,
        minecraft_versions: vec![minecraft.to_string()],
        loaders: Vec::new(),
        downloads: 0,
        date: None,
        changelog_url: None,
        files: Vec::new(),
        changelog: None,
        channel,
        dependencies: Vec::new(),
    }
}

fn picked(versions: Vec<ContentVersion>, game_versions: &[&str]) -> Option<String> {
    let game_versions: Vec<String> = game_versions.iter().map(|version| version.to_string()).collect();
    pick_version(versions, &game_versions).map(|version| version.version_number)
}

#[test]
fn the_newest_stable_release_is_taken_over_a_newer_beta() {
    let versions = vec![
        version("1.17.1", Some(Channel::Beta), "1.20.1"),
        version("1.16.1", Some(Channel::Release), "1.20.1"),
        version("1.16.0", Some(Channel::Release), "1.20.1"),
    ];
    assert_eq!(picked(versions, &[]).as_deref(), Some("1.16.1"));
}

#[test]
fn a_project_with_no_stable_release_gives_its_newest_version() {
    let versions = vec![
        version("0.3.0", Some(Channel::Alpha), "1.21.1"),
        version("0.2.0", Some(Channel::Beta), "1.21.1"),
    ];
    assert_eq!(picked(versions, &[]).as_deref(), Some("0.3.0"));
}

#[test]
fn a_platform_that_names_no_channels_gives_the_first_version_it_lists() {
    // A Solder pack lists its recommended build first, and names no channel.
    let versions = vec![version("1.2.9i", None, "1.6.4"), version("1.2.10cx", None, "1.6.4")];
    assert_eq!(picked(versions, &[]).as_deref(), Some("1.2.9i"));
}

#[test]
fn the_filters_minecraft_versions_narrow_the_choice_first() {
    let versions = vec![
        version("3.0.0", Some(Channel::Release), "1.21.1"),
        version("2.1.0", Some(Channel::Beta), "1.20.1"),
        version("2.0.0", Some(Channel::Release), "1.20.1"),
        version("1.0.0", Some(Channel::Release), "1.19.2"),
    ];
    assert_eq!(picked(versions.clone(), &["1.20.1"]).as_deref(), Some("2.0.0"));
    assert_eq!(picked(versions.clone(), &["1.19.2", "1.20.1"]).as_deref(), Some("2.0.0"));
    assert_eq!(picked(versions, &["1.18.2"]), None);
}

#[test]
fn nothing_listed_gives_nothing() {
    assert_eq!(picked(Vec::new(), &[]), None);
}
