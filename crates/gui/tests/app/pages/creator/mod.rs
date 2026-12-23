//! Tests for the creator page: how the accounts join, how sure each is, and what the filters list.

use super::*;
use lodestone_platforms::CreatorKind;

fn project(id: &str, name: &str, content_type: ContentType, downloads: u64) -> SearchResult {
    SearchResult {
        id: id.to_string(),
        slug: None,
        name: name.to_string(),
        author: None,
        description: String::new(),
        downloads,
        icon_url: None,
        banner_url: None,
        web_url: None,
        updated: None,
        content_type,
    }
}

fn profile(name: &str, projects: Vec<SearchResult>) -> CreatorProfile {
    CreatorProfile {
        id: None,
        name: name.to_string(),
        handle: None,
        kind: CreatorKind::User,
        avatar_url: None,
        bio: None,
        web_url: None,
        projects,
    }
}

/// The page opened on `mezz` on Modrinth, on visit 7.
fn opened() -> CreatorPage {
    let mut page = CreatorPage::default();
    let effects = page.show(
        7,
        CreatorRef {
            source: Source::Modrinth,
            name: "mezz".to_string(),
            id: None,
            kind: CreatorKind::User,
            project: (ContentType::Mod, "jei".to_string()),
        },
    );
    assert!(matches!(effects.as_slice(), [Effect::FindOwn { visit: 7, .. }]));
    page
}

fn answer(page: &mut CreatorPage, source: Source, result: Result<Option<CreatorProfile>, String>) -> Vec<Effect> {
    page.update(Message::Found { visit: 7, source, result })
}

fn names(page: &CreatorPage) -> Vec<&str> {
    page.listed.iter().map(|index| page.items[*index].shown.name.as_str()).collect()
}

/// `mezz` with JEI on both platforms, and a pack on CurseForge alone.
fn on_both() -> CreatorPage {
    let mut page = opened();
    answer(
        &mut page,
        Source::Modrinth,
        Ok(Some(profile("mezz", vec![project("m1", "JEI", ContentType::Mod, 10)]))),
    );
    let there = vec![
        project("c1", "J.E.I.", ContentType::Mod, 100),
        project("c2", "Pack", ContentType::Modpack, 50),
    ];
    answer(&mut page, Source::CurseForge, Ok(Some(profile("mezz", there))));
    page
}

#[test]
fn the_first_answer_starts_the_search_of_the_other_platforms_once() {
    let mut page = opened();
    let effects = answer(&mut page, Source::Modrinth, Ok(Some(profile("mezz", Vec::new()))));
    let searched: Vec<Source> = effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::FindNamed { source, .. } => Some(*source),
            _ => None,
        })
        .collect();
    assert_eq!(searched, [Source::CurseForge, Source::Ftb]);
    assert!(answer(&mut page, Source::CurseForge, Ok(None)).is_empty());
}

#[test]
fn the_other_platforms_are_searched_when_the_first_fails() {
    let mut page = opened();
    let effects = answer(&mut page, Source::Modrinth, Err("offline".to_string()));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::FindNamed { names, .. } if names.as_slice() == ["mezz"]))
    );
    // Trying again reads that platform alone.
    assert!(matches!(
        page.update(Message::Retry(Source::Modrinth)).as_slice(),
        [Effect::FindOwn { .. }]
    ));
    assert!(answer(&mut page, Source::Modrinth, Ok(None)).is_empty());
}

#[test]
fn a_project_on_two_platforms_is_one_card_and_confirms_the_account() {
    let page = on_both();
    assert_eq!(names(&page), ["JEI", "Pack"]);
    let jei = &page.items[0];
    assert_eq!(
        jei.on.iter().map(|(source, _)| *source).collect::<Vec<_>>(),
        [Source::Modrinth, Source::CurseForge]
    );
    assert_eq!(jei.shown.downloads, 110);
    assert_eq!(
        page.relations(),
        [(Source::Modrinth, Relation::Own), (Source::CurseForge, Relation::Confirmed)]
    );
}

#[test]
fn an_account_that_shares_nothing_only_has_the_name() {
    let mut page = opened();
    answer(
        &mut page,
        Source::Modrinth,
        Ok(Some(profile("mezz", vec![project("m1", "JEI", ContentType::Mod, 1)]))),
    );
    answer(
        &mut page,
        Source::CurseForge,
        Ok(Some(profile("mezz", vec![project("c1", "Other", ContentType::Mod, 1)]))),
    );
    assert_eq!(page.relations()[1], (Source::CurseForge, Relation::SameName));
    assert_eq!(names(&page).len(), 2);
}

#[test]
fn two_projects_of_one_account_stay_apart() {
    let mut page = opened();
    let twins = vec![project("a", "Core", ContentType::Mod, 1), project("b", "Core", ContentType::Mod, 2)];
    answer(&mut page, Source::Modrinth, Ok(Some(profile("mezz", twins))));
    assert_eq!(page.items.len(), 2);
}

#[test]
fn hiding_a_platform_takes_its_projects_away_and_showing_it_brings_them_back() {
    let mut page = on_both();
    page.update(Message::Content(Some(ContentType::Modpack)));
    assert_eq!(names(&page), ["Pack"]);
    page.update(Message::Toggle(Source::CurseForge));
    assert_eq!(names(&page), ["JEI"], "no pack is left, so the pack filter goes too");
    assert_eq!(page.items[0].shown.downloads, 10);
    page.update(Message::Toggle(Source::CurseForge));
    assert_eq!(names(&page), ["JEI", "Pack"]);
}

#[test]
fn the_filter_and_the_sort_order_what_is_listed() {
    let mut page = on_both();
    page.update(Message::Query(" pa".to_string()));
    assert_eq!(names(&page), ["Pack"]);
    page.update(Message::Query(String::new()));
    page.update(Message::SortSelected(2));
    assert_eq!(names(&page), ["JEI", "Pack"]);
}

#[test]
fn a_card_opens_its_project_on_the_platform_it_came_from() {
    let mut page = on_both();
    let effects = page.update(Message::Open {
        source: Source::CurseForge,
        id: "c2".to_string(),
    });
    match effects.as_slice() {
        [Effect::OpenResource(listing)] => {
            assert_eq!((listing.source, listing.content), (Source::CurseForge, ContentType::Modpack));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_answer_for_another_visit_is_dropped() {
    let mut page = opened();
    let stale = Message::Found {
        visit: 6,
        source: Source::Modrinth,
        result: Ok(Some(profile("someone", vec![project("x", "X", ContentType::Mod, 1)]))),
    };
    assert!(page.update(stale).is_empty());
    assert!(page.items.is_empty());
}
