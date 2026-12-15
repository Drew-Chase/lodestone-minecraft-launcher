use super::*;
use crate::app::pages::library::instance::fixture;

#[test]
fn a_game_matches_only_the_same_version_loader_and_loader_version() {
    let mut instance = fixture("a", "Pack", Loader::Fabric);
    instance.loader_version = Some("0.16.9".into());
    let game = Game::of(&instance);
    assert!(game.matches(&instance));

    let other_loader = Game {
        loader_version: Some("0.16.10".into()),
        ..game.clone()
    };
    assert!(!other_loader.matches(&instance));
    let other_version = Game {
        minecraft_version: "1.21.1".into(),
        ..game
    };
    assert!(!other_version.matches(&instance));
}

#[test]
fn a_vanilla_instance_reads_as_no_loader_version_whatever_its_row_holds() {
    let mut instance = fixture("a", "Pack", Loader::Vanilla);
    instance.loader_version = Some("left over".into());
    assert_eq!(Game::of(&instance).loader_version, None);
}

#[test]
fn a_switched_instance_names_the_new_game_and_keeps_the_rest() {
    let instance = fixture("a", "Pack", Loader::Vanilla);
    let game = Game {
        minecraft_version: "1.21.1".into(),
        loader: Loader::NeoForge,
        loader_version: Some("21.1.77".into()),
    };
    let prepared = Prepared {
        version_id: "neoforge-21.1.77".into(),
        java_name: "java-runtime-delta".into(),
    };
    let switched = switched(instance.clone(), &game, &prepared);
    assert!(game.matches(&switched));
    assert_eq!(switched.version_id.as_deref(), Some("neoforge-21.1.77"));
    assert_eq!(switched.java_component.as_deref(), Some("java-runtime-delta"));
    assert_eq!(switched.name, instance.name);
}
