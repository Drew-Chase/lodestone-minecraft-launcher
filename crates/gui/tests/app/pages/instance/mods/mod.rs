use super::*;
use lodestone_loaders::{ModDependency, ModDependencyKind};
use lodestone_platforms::ContentType;

/// A mod the folder holds, with the name and author given.
fn entry(file_name: &str, name: &str, author: Option<&str>, enabled: bool) -> ModFile {
    ModFile {
        file_name: file_name.to_string(),
        enabled,
        name: name.to_string(),
        author: author.map(str::to_string),
        version: None,
        id: None,
        dependencies: Vec::new(),
        icon: None,
    }
}

/// A mod the folder holds, which declares the id `id` and names each of `needs` as a dependency of the kind given.
fn named(file_name: &str, name: &str, id: &str, enabled: bool, needs: &[(&str, ModDependencyKind)]) -> ModFile {
    ModFile {
        id: Some(id.to_string()),
        dependencies: needs
            .iter()
            .map(|(needed, kind)| ModDependency {
                id: needed.to_string(),
                kind: *kind,
                version_range: None,
            })
            .collect(),
        ..entry(file_name, name, None, enabled)
    }
}

/// A folder with Fabric API, which Sodium requires, and Iris, which optionally uses it while switched off. Lithium
/// declares it incompatible, which is not a use, so Lithium is not a dependent.
fn library_folder() -> State {
    let mut state = State::default();
    state.set_mods(vec![
        named("fabric-api.jar", "Fabric API", "fabric-api", true, &[]),
        named("iris.jar.disabled", "Iris", "iris", false, &[("fabric-api", ModDependencyKind::Optional)]),
        named("sodium.jar", "Sodium", "sodium", true, &[("fabric-api", ModDependencyKind::Required)]),
        named(
            "lithium.jar",
            "Lithium",
            "lithium",
            true,
            &[("fabric-api", ModDependencyKind::Incompatible)],
        ),
    ]);
    state
}

fn sample() -> State {
    let mut state = State::default();
    state.set_mods(vec![
        entry("sodium.jar", "Sodium", Some("jellysquid3"), true),
        entry("lithium.jar", "Lithium", Some("CaffeineMC"), true),
        entry("zoomies.jar.disabled", "Zoomies", None, false),
    ]);
    state
}

fn visible_names(state: &State) -> Vec<&str> {
    state.visible.iter().map(|&index| state.rows[index].file.name.as_str()).collect()
}

/// The record of the jar `file_name`, as the platform sources it from project `project_id`.
fn source(file_name: &str, project_id: &str) -> ModSource {
    ModSource {
        instance: "a".to_string(),
        platform: "modrinth".to_string(),
        project_id: project_id.to_string(),
        version_id: format!("{project_id}-1"),
        version_number: None,
        name: project_id.to_string(),
        file_name: file_name.to_string(),
        sha1: None,
    }
}

/// A release with the given id, which an update or a switch names.
fn release(id: &str) -> ContentVersion {
    ContentVersion {
        id: id.to_string(),
        project_id: Some("sodium".to_string()),
        name: None,
        version_number: id.to_string(),
        content_type: ContentType::Mod,
        minecraft_versions: Vec::new(),
        loaders: Vec::new(),
        downloads: 0,
        date: None,
        changelog_url: None,
        files: Vec::new(),
        changelog: None,
        channel: None,
        dependencies: Vec::new(),
    }
}

#[test]
fn an_empty_filter_shows_every_mod() {
    assert_eq!(
        visible_names(&sample()),
        ["Sodium", "Lithium", "Zoomies"],
        "kept in the order the folder was read"
    );
}

#[test]
fn text_matches_names_and_authors_ignoring_case() {
    let mut state = sample();
    let _ = state.update(Message::Query("CAFF".to_string()));
    assert_eq!(visible_names(&state), ["Lithium"]);
    let _ = state.update(Message::Query("sodium".to_string()));
    assert_eq!(visible_names(&state), ["Sodium"]);
}

#[test]
fn a_toggle_waits_for_the_root_to_rename_the_jar() {
    let mut state = sample();
    let before: Vec<bool> = state.rows.iter().map(|row| row.file.enabled).collect();
    let file_name = state.rows[1].file.file_name.clone();
    let _ = state.update(Message::Toggle { file_name, enabled: false });
    let after: Vec<bool> = state.rows.iter().map(|row| row.file.enabled).collect();
    assert_eq!(before, after, "the row switches only once the jar has been renamed");
}

#[test]
fn renamed_moves_the_row_to_the_new_name_and_switch() {
    let mut state = sample();
    let from = state.rows[1].file.file_name.clone();
    let to = format!("{from}.disabled");
    state.renamed(&from, &to, false);
    assert!(state.row(&from).is_none(), "the old name is gone");
    assert!(
        state.row(&to).is_some_and(|row| !row.file.enabled),
        "the new name is listed as switched off"
    );
}

#[test]
fn a_scroll_keeps_the_hover_while_the_pointer_stays_over_the_row() {
    let mut state = sample();
    let file_name = state.rows[0].file.file_name.clone();
    let _ = state.update(Message::Hover {
        file_name: file_name.clone(),
        hovered: true,
    });
    assert_eq!(state.hovered.as_deref(), Some(file_name.as_str()));
    let _ = state.update(Message::Scrolled(10.0));
    assert_eq!(
        state.hovered.as_deref(),
        Some(file_name.as_str()),
        "the row is still under the pointer, and a row the scroll moves away reports its own exit"
    );
}

#[test]
fn an_empty_folder_lists_nothing() {
    let mut state = State::default();
    state.set_mods(Vec::new());
    assert!(state.visible.is_empty());
}

#[test]
fn a_recorded_source_joins_its_mod_on_every_read_of_the_folder() {
    let mut state = sample();
    state.apply_sources(vec![source("sodium.jar", "sodium")]);
    assert_eq!(
        state
            .row("sodium.jar")
            .and_then(|row| row.source.as_ref())
            .map(|record| record.project_id.as_str()),
        Some("sodium")
    );

    state.set_mods(vec![entry("sodium.jar", "Sodium", None, true)]);
    assert!(
        state.row("sodium.jar").is_some_and(|row| row.source.is_some()),
        "a rescan keeps the source"
    );
}

#[test]
fn a_jar_that_is_gone_forgets_its_source() {
    let mut state = sample();
    state.apply_sources(vec![source("sodium.jar", "sodium")]);
    state.set_mods(vec![entry("lithium.jar", "Lithium", None, true)]);
    state.set_mods(vec![entry("sodium.jar", "Sodium", None, true)]);
    assert!(state.row("sodium.jar").is_some_and(|row| row.source.is_none()));
}

#[test]
fn a_recorded_source_is_applied_to_its_row_at_once() {
    let mut state = sample();
    state.apply_source(source("lithium.jar", "lithium"));
    assert!(state.row("lithium.jar").is_some_and(|row| row.source.is_some()));
    state.forget_source("lithium.jar");
    assert!(state.row("lithium.jar").is_some_and(|row| row.source.is_none()));
}

#[test]
fn identified_jars_gain_their_source_at_once() {
    let mut state = sample();
    state.apply_checks(vec![source("zoomies.jar.disabled", "zoomies")], HashMap::new(), &[]);
    assert!(state.row("zoomies.jar.disabled").is_some_and(|row| row.source.is_some()));
}

#[test]
fn a_check_gives_each_checked_mod_its_update_and_clears_the_rest() {
    let mut state = sample();
    let found = HashMap::from([("sodium.jar".to_string(), release("sodium-2"))]);
    state.apply_checks(Vec::new(), found, &["sodium.jar".to_string(), "lithium.jar".to_string()]);
    assert!(state.row("sodium.jar").is_some_and(|row| row.update.is_some()));
    assert!(state.row("lithium.jar").is_some_and(|row| row.update.is_none()));

    state.apply_checks(Vec::new(), HashMap::new(), &["sodium.jar".to_string()]);
    assert!(
        state.row("sodium.jar").is_some_and(|row| row.update.is_none()),
        "a check that finds nothing clears the update"
    );
}

#[test]
fn turning_the_update_checks_off_forgets_the_shown_updates_and_no_check_adds_one() {
    let mut state = sample();
    state.apply_checks(
        Vec::new(),
        HashMap::from([("sodium.jar".to_string(), release("sodium-2"))]),
        &["sodium.jar".to_string()],
    );
    state.set_updates_disabled(true);
    assert!(state.row("sodium.jar").is_some_and(|row| row.update.is_none()));
    assert_eq!(state.update_count(), 0);

    state.apply_checks(
        Vec::new(),
        HashMap::from([("sodium.jar".to_string(), release("sodium-3"))]),
        &["sodium.jar".to_string()],
    );
    assert!(
        state.row("sodium.jar").is_some_and(|row| row.update.is_none()),
        "a check in flight adds nothing"
    );
}

#[test]
fn an_update_outlives_a_rescan_until_the_check_clears_it() {
    let mut state = sample();
    state.apply_checks(
        Vec::new(),
        HashMap::from([("sodium.jar".to_string(), release("sodium-2"))]),
        &["sodium.jar".to_string()],
    );
    state.set_mods(vec![entry("sodium.jar", "Sodium", None, true)]);
    assert!(state.row("sodium.jar").is_some_and(|row| row.update.is_some()));
}

#[test]
fn the_updates_chip_narrows_the_list_to_the_mods_with_a_newer_release() {
    let mut state = sample();
    let found = HashMap::from([("lithium.jar".to_string(), release("lithium-2"))]);
    state.apply_checks(Vec::new(), found, &["sodium.jar".to_string(), "lithium.jar".to_string()]);
    assert_eq!(state.update_count(), 1);

    let _ = state.update(Message::Updates(true));
    assert_eq!(visible_names(&state), ["Lithium"]);

    let _ = state.update(Message::Query("sod".to_string()));
    assert!(state.visible.is_empty(), "the chip and the text both have to pass");

    let _ = state.update(Message::Updates(false));
    assert_eq!(visible_names(&state), ["Sodium"]);
}

#[test]
fn scrolling_is_remembered_and_a_new_filter_goes_back_to_the_top() {
    let mut state = sample();
    let _ = state.update(Message::Scrolled(300.0));
    assert_eq!(state.scroll_y, 300.0);
    let _ = state.update(Message::Query("lith".to_string()));
    assert_eq!(state.scroll_y, 0.0);
}

#[test]
fn a_mod_being_acted_on_is_marked_until_it_lands() {
    let mut state = sample();
    state.set_busy("sodium.jar", true);
    assert!(state.busy.contains("sodium.jar"));
    state.set_busy("sodium.jar", false);
    assert!(!state.busy.contains("sodium.jar"));
}

#[test]
fn a_mod_another_mod_uses_is_a_library() {
    let state = library_folder();
    assert!(state.row("fabric-api.jar").is_some_and(|row| row.library));
    assert!(state.row("sodium.jar").is_some_and(|row| !row.library), "nothing names Sodium");
}

#[test]
fn only_a_dependency_a_mod_uses_makes_a_library() {
    let mut state = State::default();
    state.set_mods(vec![
        named(
            "breaker.jar",
            "Breaker",
            "breaker",
            true,
            &[
                ("a", ModDependencyKind::Incompatible),
                ("b", ModDependencyKind::LoadBefore),
                ("c", ModDependencyKind::Discouraged),
            ],
        ),
        named("a.jar", "A", "a", true, &[]),
        named("b.jar", "B", "b", true, &[]),
        named("c.jar", "C", "c", true, &[]),
    ]);
    assert!(state.rows.iter().all(|row| !row.library), "no mod is used by another");
}

#[test]
fn a_library_lists_the_mods_that_name_it_and_how_they_name_it() {
    let state = library_folder();
    let dependents = state.dependents_of("fabric-api.jar").expect("the folder holds Fabric API");
    assert_eq!(dependents.name, "Fabric API");
    let lines: Vec<(&str, DependentKind, bool)> = dependents
        .lines
        .iter()
        .map(|line| (line.name.as_str(), line.kind, line.enabled))
        .collect();
    assert_eq!(
        lines,
        [("Iris", DependentKind::Optional, false), ("Sodium", DependentKind::Required, true)]
    );
}

#[test]
fn a_mod_nothing_names_has_no_dependents_to_list() {
    let state = library_folder();
    assert!(state.dependents_of("sodium.jar").is_some_and(|dependents| dependents.lines.is_empty()));
    assert!(state.dependents_of("missing.jar").is_none(), "a folder without the mod has none");
}

#[test]
fn a_switched_off_dependent_keeps_its_library() {
    let mut state = library_folder();
    state.renamed("sodium.jar", "sodium.jar.disabled", false);
    assert!(
        state.row("fabric-api.jar").is_some_and(|row| row.library),
        "the dependency is still declared"
    );
    assert!(
        state
            .dependents_of("fabric-api.jar")
            .is_some_and(|dependents| { dependents.lines.iter().any(|line| line.name == "Sodium" && !line.enabled) })
    );
}

#[test]
fn a_rescan_that_drops_the_last_dependent_ends_the_library() {
    let mut state = library_folder();
    state.set_mods(vec![named("fabric-api.jar", "Fabric API", "fabric-api", true, &[])]);
    assert!(state.row("fabric-api.jar").is_some_and(|row| !row.library));
}

#[test]
fn the_disabled_chip_narrows_the_list_to_the_mods_that_are_switched_off() {
    let mut state = sample();
    assert_eq!(state.disabled_count(), 1);

    let _ = state.update(Message::Disabled(true));
    assert_eq!(visible_names(&state), ["Zoomies"]);

    let _ = state.update(Message::Query("sod".to_string()));
    assert!(state.visible.is_empty(), "the chip and the text both have to pass");

    let _ = state.update(Message::Disabled(false));
    assert_eq!(visible_names(&state), ["Sodium"]);
}

#[test]
fn a_mod_switched_on_leaves_the_disabled_list_and_one_switched_off_joins_it() {
    let mut state = sample();
    let _ = state.update(Message::Disabled(true));

    state.renamed("zoomies.jar.disabled", "zoomies.jar", true);
    assert!(state.visible.is_empty(), "the mod is on now, so the chip no longer lists it");

    state.renamed("sodium.jar", "sodium.jar.disabled", false);
    assert_eq!(visible_names(&state), ["Sodium"]);
    assert_eq!(state.disabled_count(), 1);
}

#[test]
fn update_all_takes_the_mods_with_a_release_and_a_source_that_are_not_busy() {
    let mut state = sample();
    state.apply_sources(vec![source("sodium.jar", "AANobbMI"), source("lithium.jar", "gvQqBUqZ")]);
    let found = HashMap::from([
        ("sodium.jar".to_string(), release("sodium-2")),
        ("lithium.jar".to_string(), release("lithium-2")),
        ("zoomies.jar.disabled".to_string(), release("zoomies-2")),
    ]);
    let checked = ["sodium.jar".to_string(), "lithium.jar".to_string(), "zoomies.jar.disabled".to_string()];
    state.apply_checks(Vec::new(), found, &checked);
    assert_eq!(
        state.updatable(),
        ["sodium.jar", "lithium.jar"],
        "Zoomies has no source to take its release from"
    );

    state.set_busy("sodium.jar", true);
    assert_eq!(state.updatable(), ["lithium.jar"], "a mod whose action is in flight is left out");
}

/// A copy of the mod `name`, which declares the id `id` at `version`, under the file name given.
fn copy(file_name: &str, name: &str, id: &str, version: &str, enabled: bool) -> ModFile {
    ModFile {
        version: Some(version.to_string()),
        ..named(file_name, name, id, enabled, &[])
    }
}

#[test]
fn jars_sharing_a_mod_id_are_duplicates_whatever_their_versions_and_names() {
    let mut state = State::default();
    state.set_mods(vec![
        copy("sodium-0.5.3.jar", "Sodium", "sodium", "0.5.3", true),
        copy("Sodium manual copy.jar", "Sodium (manual)", "sodium", "0.5.8", true),
        copy("sodium-0.4.jar.disabled", "Sodium", "sodium", "0.4", false),
        named("lithium.jar", "Lithium", "lithium", true, &[]),
    ]);
    assert_eq!(
        state.rows().iter().map(|row| row.duplicate).collect::<Vec<_>>(),
        [true, true, true, false],
        "every copy of Sodium is a duplicate, switched off or not, and Lithium is alone"
    );
    assert_eq!(state.duplicate_count(), 3);
}

#[test]
fn a_jar_that_declares_no_id_is_never_a_duplicate() {
    let mut state = State::default();
    state.set_mods(vec![entry("one.jar", "One", None, true), entry("two.jar", "Two", None, true)]);
    assert_eq!(state.duplicate_count(), 0, "two jars that declare no id share none");
}

#[test]
fn the_duplicates_chip_narrows_the_list_to_the_mods_sharing_an_id() {
    let mut state = State::default();
    state.set_mods(vec![
        named("lithium.jar", "Lithium", "lithium", true, &[]),
        copy("sodium.jar", "Sodium", "sodium", "0.5.3", true),
        copy("sodium-manual.jar", "Sodium (manual)", "sodium", "0.5.8", true),
    ]);
    let _ = state.update(Message::Duplicates(true));
    assert_eq!(visible_names(&state), ["Sodium", "Sodium (manual)"]);

    let _ = state.update(Message::Query("lith".to_string()));
    assert!(state.visible.is_empty(), "the chip and the text both have to pass");

    let _ = state.update(Message::Query(String::new()));
    let _ = state.update(Message::Duplicates(false));
    assert_eq!(visible_names(&state), ["Lithium", "Sodium", "Sodium (manual)"]);
}

#[test]
fn a_switched_off_copy_is_still_a_duplicate() {
    let mut state = State::default();
    state.set_mods(vec![
        copy("sodium.jar", "Sodium", "sodium", "0.5.3", true),
        copy("sodium-manual.jar", "Sodium (manual)", "sodium", "0.5.8", true),
    ]);
    state.renamed("sodium-manual.jar", "sodium-manual.jar.disabled", false);
    assert!(state.row("sodium-manual.jar.disabled").is_some_and(|row| row.duplicate));
    assert_eq!(state.duplicate_count(), 2, "the copy a switch leaves behind still shares the id");
}

#[test]
fn a_rescan_that_leaves_one_copy_ends_the_duplicate() {
    let mut state = State::default();
    state.set_mods(vec![
        copy("sodium.jar", "Sodium", "sodium", "0.5.3", true),
        copy("sodium-manual.jar", "Sodium (manual)", "sodium", "0.5.8", true),
    ]);
    assert_eq!(state.duplicate_count(), 2);

    state.set_mods(vec![copy("sodium.jar", "Sodium", "sodium", "0.5.3", true)]);
    assert_eq!(state.duplicate_count(), 0, "a lone copy is no duplicate, so the chip has nothing to show");
    assert!(state.row("sodium.jar").is_some_and(|row| !row.duplicate));
}
