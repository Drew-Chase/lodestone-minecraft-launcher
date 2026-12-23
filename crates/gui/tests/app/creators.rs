//! Tests for `creators`: who counts as the same creator, which names are searched for, and which visits the history keeps.

use super::*;

/// A project called `name`.
pub fn project(id: &str, name: &str, content_type: ContentType) -> SearchResult {
    SearchResult {
        id: id.to_string(),
        slug: None,
        name: name.to_string(),
        author: None,
        description: String::new(),
        downloads: 10,
        icon_url: None,
        banner_url: None,
        web_url: None,
        updated: None,
        content_type,
    }
}

/// The account `name`, which publishes `projects`.
pub fn account(name: &str, projects: Vec<SearchResult>) -> CreatorProfile {
    CreatorProfile {
        id: Some(name.to_string()),
        name: name.to_string(),
        handle: None,
        kind: CreatorKind::User,
        avatar_url: None,
        bio: None,
        web_url: None,
        projects,
    }
}

fn member(name: &str, handle: Option<&str>) -> Creator {
    Creator {
        id: Some(format!("id of {name}")),
        kind: CreatorKind::User,
        handle: handle.map(str::to_string),
        name: name.to_string(),
        role: None,
        avatar_url: None,
    }
}

fn listing(source: Source, author: Option<&str>) -> Listing {
    Listing {
        source,
        content: ContentType::Mod,
        project_id: "sodium".to_string(),
        name: "Sodium".to_string(),
        author: author.map(str::to_string),
        summary: String::new(),
        downloads: 0,
        icon_url: None,
        web_url: None,
        updated: None,
    }
}

#[test]
fn a_name_is_the_same_whatever_its_case_spaces_and_punctuation() {
    assert!(same_name("Jelly_Squid 3", "jellysquid3"));
    assert!(!same_name("jellysquid3", "jellysquid"));
    assert!(!same_name("___", "---"), "names with nothing to compare match nobody");
    assert!(same_name("FTB", "FTB Team"), "FTB's team goes by both");
}

#[test]
fn accounts_share_a_project_only_when_its_name_and_type_match() {
    let own = account("mezz", vec![project("1", "Just Enough Items (JEI)", ContentType::Mod)]);
    let same = account("mezz", vec![project("9", "Just Enough Items JEI", ContentType::Mod)]);
    let pack = account("mezz", vec![project("9", "Just Enough Items (JEI)", ContentType::Modpack)]);
    let nameless = account("mezz", vec![project("9", "???", ContentType::Mod)]);
    assert!(share_a_project(&own, &same));
    assert!(!share_a_project(&own, &pack));
    assert!(!share_a_project(&nameless, &nameless));
}

#[test]
fn the_creator_pressed_is_found_by_either_name_and_else_the_first_is_taken() {
    let creators = [member("CaffeineMC", Some("caffeinemc")), member("JellySquid", Some("jellysquid3"))];
    let found = |name: &str| named_among(&creators, name).map(|creator| creator.name.as_str());
    assert_eq!(found("jellysquid"), Some("JellySquid"));
    assert_eq!(found("jellysquid3"), Some("JellySquid"));
    assert_eq!(found("Somebody in the jar"), Some("CaffeineMC"));
    assert!(named_among(&[], "anyone").is_none());
}

#[test]
fn the_other_platforms_are_searched_for_the_shown_name_and_the_address() {
    assert_eq!(search_names("JellySquid", Some("jellysquid3")), ["JellySquid", "jellysquid3"]);
    assert_eq!(search_names("mezz", Some("Mezz")), ["mezz"]);
    assert_eq!(search_names("FTB Team", None), ["FTB Team", "FTB"]);
    assert_eq!(addresses(&["Team Name".to_string()]), ["TeamName", "Team-Name"]);
    assert_eq!(addresses(&["mezz".to_string(), "Mezz".to_string()]), ["mezz"]);
}

#[test]
fn a_project_opens_a_creator_only_when_its_platform_publishes_one() {
    assert_eq!(
        CreatorRef::of(&listing(Source::Modrinth, Some("IMS")))
            .map(|creator| creator.name)
            .as_deref(),
        Some("IMS")
    );
    assert!(CreatorRef::of(&listing(Source::Modrinth, None)).is_none());
    assert!(CreatorRef::of(&listing(Source::Modrinth, Some("  "))).is_none());
    assert!(CreatorRef::of(&listing(Source::AtLauncher, Some("IMS"))).is_none());
}

#[test]
fn a_visit_is_kept_while_the_history_holds_it() {
    let target = |author: &str| Target::Creator(CreatorRef::of(&listing(Source::Modrinth, Some(author))).expect("named"));
    let name = |visits: &Visits, visit: u64| match visits.target(visit) {
        Some(Target::Creator(creator)) => Some(creator.name.clone()),
        _ => None,
    };
    let mut visits = Visits::default();
    let first = visits.start(target("one"), |_| true);
    let second = visits.start(target("two"), |visit| visit == first);
    assert_eq!((name(&visits, first), name(&visits, second)), (Some("one".into()), Some("two".into())));
    let third = visits.start(target("three"), |visit| visit == second);
    assert_eq!(name(&visits, first), None, "the history dropped it");
    assert_eq!(name(&visits, third).as_deref(), Some("three"));
}
