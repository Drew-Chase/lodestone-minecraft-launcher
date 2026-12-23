use super::filters::{FilterMessage, Kind};
use super::query::{PAGE_SIZE, Results};
use super::*;
use lodestone_platforms::{CategoryGroup, Facet, SearchResult};

/// A hit with `id` and no details.
fn hit(id: &str) -> SearchResult {
    SearchResult {
        id: id.to_string(),
        slug: None,
        name: format!("Pack {id}"),
        author: None,
        description: String::new(),
        downloads: 0,
        icon_url: None,
        banner_url: None,
        web_url: None,
        updated: None,
        content_type: ContentType::Modpack,
    }
}

/// The search a page's effects ask for, if any.
fn search_of(effects: &[Effect]) -> Option<&Search> {
    effects.iter().find_map(|effect| match effect {
        Effect::Search(search) => Some(search),
        _ => None,
    })
}

/// A page on Modrinth with `hits` answered for its first page.
fn answered(hits: usize, total: u64) -> Discover {
    let mut page = Discover::new(Source::Modrinth);
    let effects = page.opening();
    let search = search_of(&effects).expect("opening searches").clone();
    let page_hits = (0..hits).map(|index| hit(&index.to_string())).collect();
    page.update(Message::SearchFinished {
        key: search.key,
        offset: search.offset,
        generation: search.generation,
        result: Ok(SearchPage { hits: page_hits, total }),
        elapsed_ms: 12,
    });
    page
}

#[test]
fn a_new_page_browses_modpacks_with_the_first_sort_of_its_platform() {
    let page = Discover::new(Source::Modrinth);
    assert_eq!(page.content, ContentType::Modpack);
    assert_eq!(page.sort, SearchSort::Relevance);
    assert_eq!(page.view, DiscoverView::Grid);
}

#[test]
fn a_tab_the_platform_does_not_host_is_ignored() {
    let mut page = Discover::new(Source::Ftb);
    let effects = page.update(Message::ContentSelected(ContentType::Shader));
    assert!(effects.is_empty());
    assert_eq!(page.content, ContentType::Modpack);
}

#[test]
fn switching_to_a_platform_without_the_tab_falls_back_to_modpacks() {
    let mut page = Discover::new(Source::Modrinth);
    page.update(Message::ContentSelected(ContentType::Shader));
    assert_eq!(page.content, ContentType::Shader);
    page.update(Message::SourceSelected(Source::Ftb));
    assert_eq!(page.source, Source::Ftb);
    assert_eq!(page.content, ContentType::Modpack);
    assert_eq!(page.sort, SearchSort::Popular, "FTB can only express its popular sort");
}

#[test]
fn a_disabled_platform_cannot_be_picked() {
    // Only CurseForge can be disabled, and only in a build made without its key.
    let Some(disabled) = Source::ALL.into_iter().find(|source| !source.enabled()) else {
        return;
    };
    let mut page = Discover::new(Source::Modrinth);
    let effects = page.update(Message::SourceSelected(disabled));
    assert!(effects.is_empty());
    assert_eq!(page.source, Source::Modrinth);
}

#[test]
fn typing_waits_and_only_the_latest_pause_searches() {
    let mut page = answered(3, 3);
    let first = page.update(Message::QueryChanged("so".to_string()));
    let Some(Effect::Debounce(stale)) = first.first().cloned() else {
        panic!("typing debounces");
    };
    let second = page.update(Message::QueryChanged("sodium".to_string()));
    let Some(Effect::Debounce(latest)) = second.first().cloned() else {
        panic!("typing debounces");
    };
    assert!(page.update(Message::SearchDue(stale)).is_empty(), "an older pause is stale");
    let effects = page.update(Message::SearchDue(latest));
    let search = search_of(&effects).expect("the latest pause searches");
    assert_eq!(search.key.text, "sodium");
    assert_eq!(search.offset, 0);
}

#[test]
fn an_answer_to_an_older_search_is_dropped() {
    let mut page = Discover::new(Source::Modrinth);
    let effects = page.opening();
    let search = search_of(&effects).expect("opening searches").clone();
    page.update(Message::SearchNow);
    let stale = page.update(Message::SearchFinished {
        key: search.key,
        offset: search.offset,
        generation: search.generation,
        result: Ok(SearchPage {
            hits: vec![hit("old")],
            total: 1,
        }),
        elapsed_ms: 5,
    });
    assert!(stale.is_empty());
    assert!(page.results.hits.is_empty(), "the stale page never reaches the screen");
}

#[test]
fn a_recent_first_page_comes_from_the_cache() {
    let mut page = answered(2, 2);
    page.update(Message::ContentSelected(ContentType::ResourcePack));
    let effects = page.update(Message::SearchNow);
    let search = search_of(&effects).expect("a new tab searches").clone();
    page.update(Message::SearchFinished {
        key: search.key,
        offset: search.offset,
        generation: search.generation,
        result: Ok(SearchPage {
            hits: vec![hit("pack")],
            total: 1,
        }),
        elapsed_ms: 9,
    });
    let back = page.update(Message::ContentSelected(ContentType::Modpack));
    assert!(search_of(&back).is_none(), "the first modpack page is still cached");
    assert!(page.results.cached);
    assert_eq!(page.results.hits.len(), 2);
}

#[test]
fn scrolling_near_the_end_asks_for_the_next_page() {
    let mut page = answered(20, 45);
    let far = page.update(Message::Scrolled {
        remaining: 2000.0,
        offset: 0.0,
    });
    assert!(far.is_empty(), "far from the end, nothing is asked for");
    let near = page.update(Message::Scrolled {
        remaining: 120.0,
        offset: 0.0,
    });
    let search = search_of(&near).expect("near the end, the next page is asked for");
    assert_eq!(search.offset, 20);
}

#[test]
fn a_platform_that_reports_no_total_has_more_only_while_pages_are_full() {
    let full = Results {
        hits: vec![hit("a"); PAGE_SIZE as usize],
        last_page: PAGE_SIZE as usize,
        ..Results::default()
    };
    assert!(full.has_more());
    let short = Results {
        hits: vec![hit("a"); 3],
        last_page: 3,
        ..Results::default()
    };
    assert!(!short.has_more());
}

#[test]
fn the_sidebar_picks_follow_the_facets_the_platform_offers() {
    let mut page = answered(0, 0);
    page.update(Message::FacetsLoaded {
        source: Source::Modrinth,
        content: ContentType::Modpack,
        result: Ok(Facets {
            category_groups: vec![CategoryGroup {
                header: "categories".to_string(),
                categories: vec![Facet {
                    id: "magic".to_string(),
                    name: "Magic".to_string(),
                }],
            }],
            loaders: vec!["fabric".to_string()],
            game_versions: vec!["1.20.1".to_string()],
            multiple: true,
            ..Facets::default()
        }),
    });
    let effects = page.update(Message::Filter(FilterMessage::Pick(Kind::Category, "magic".to_string())));
    assert_eq!(page.filters.categories, ["magic"]);
    assert!(search_of(&effects).is_some());
    page.update(Message::Filter(FilterMessage::Pick(Kind::Category, "magic".to_string())));
    assert!(page.filters.categories.is_empty(), "picking a picked category drops it");
    page.update(Message::Filter(FilterMessage::Pick(Kind::Loader, "fabric".to_string())));
    assert_eq!(page.filters.loaders, ["fabric"]);
}

/// Answers the search `effects` ask for, with `hits` hits out of `total`.
fn answer(page: &mut Discover, effects: &[Effect], hits: usize, total: u64) {
    let search = search_of(effects).expect("a search was asked for").clone();
    let page_hits = (0..hits).map(|index| hit(&index.to_string())).collect();
    page.update(Message::SearchFinished {
        key: search.key,
        offset: search.offset,
        generation: search.generation,
        result: Ok(SearchPage { hits: page_hits, total }),
        elapsed_ms: 12,
    });
}

#[test]
fn a_new_search_starts_the_results_back_at_the_top() {
    let mut page = answered(3, 3);
    page.update(Message::QueryChanged("sodium".to_string()));
    let effects = page.update(Message::SearchDue(page.generation));
    assert!(effects.iter().any(|effect| matches!(effect, Effect::ScrollToTop)));
    assert!(search_of(&effects).is_some());
}

#[test]
fn a_page_the_cache_holds_is_shown_without_asking_the_platform_again() {
    let mut page = answered(20, 40);
    let effects = page.update(Message::Scrolled { remaining: 0.0, offset: 0.0 });
    answer(&mut page, &effects, 20, 40);
    page.update(Message::ContentSelected(ContentType::ResourcePack));
    let back = page.update(Message::ContentSelected(ContentType::Modpack));
    assert!(search_of(&back).is_none(), "the first page is still cached");
    assert_eq!(page.results.hits.len(), 20);
    let more = page.update(Message::Scrolled { remaining: 0.0, offset: 0.0 });
    assert!(search_of(&more).is_none(), "the second page is cached too");
    assert_eq!(page.results.hits.len(), 40);
    assert!(page.results.cached);
}

#[test]
fn the_filters_pin_once_the_page_scrolls_up_to_them() {
    let mut page = answered(20, 45);
    let top = filters_top(true);
    page.update(Message::Scrolled {
        remaining: 2000.0,
        offset: top - GAP - 1.0,
    });
    assert!(!filters_pinned(page.scroll_y, true), "the filters have not reached the top yet");
    page.update(Message::Scrolled {
        remaining: 2000.0,
        offset: top - GAP,
    });
    assert!(filters_pinned(page.scroll_y, true), "the filters pin where they meet the top gap");
    page.update(Message::Scrolled {
        remaining: 2000.0,
        offset: 4000.0,
    });
    assert!(filters_pinned(page.scroll_y, true), "and stay pinned as the results scroll on");
}

#[test]
fn a_page_without_a_hero_keeps_its_filters_at_the_top() {
    assert!(filters_pinned(0.0, false));
}

#[test]
fn the_pointer_over_a_card_marks_it_until_it_leaves() {
    let mut page = answered(3, 3);
    page.update(Message::Hover {
        project_id: "1".to_string(),
        hovered: true,
    });
    assert!(page.is_hovered("1"));
    assert!(!page.is_hovered("0"));
    page.update(Message::Hover {
        project_id: "1".to_string(),
        hovered: false,
    });
    assert!(!page.is_hovered("1"));
}

#[test]
fn an_exit_clears_only_the_card_it_was_for() {
    let mut page = answered(3, 3);
    page.update(Message::Hover {
        project_id: "2".to_string(),
        hovered: true,
    });
    page.update(Message::Hover {
        project_id: "1".to_string(),
        hovered: false,
    });
    assert!(page.is_hovered("2"), "a late exit for another card leaves this one hovered");
}

#[test]
fn a_scroll_keeps_the_hover_while_the_pointer_stays_over_the_card() {
    let mut page = answered(3, 3);
    page.update(Message::Hover {
        project_id: "1".to_string(),
        hovered: true,
    });
    page.update(Message::Scrolled {
        remaining: 2000.0,
        offset: 10.0,
    });
    assert!(page.is_hovered("1"), "the card is still under the pointer");
}

#[test]
fn a_layout_is_saved_under_its_key_and_read_back() {
    for view in [DiscoverView::Grid, DiscoverView::Compact, DiscoverView::Table] {
        assert_eq!(DiscoverView::from_key(view.key()), Some(view));
    }
    assert_eq!(DiscoverView::from_key("gallery"), None, "an unknown key falls back to the default layout");
}

#[test]
fn a_large_count_is_shortened_up_to_billions() {
    assert_eq!(card::short_count(512), "512");
    assert_eq!(card::short_count(9_400), "9.4K");
    assert_eq!(card::short_count(18_200_000), "18.2M");
    assert_eq!(card::short_count(2_111_300_000), "2.1B");
}
