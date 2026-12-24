use lodestone_platforms::{ContentFile, DependencyKind, VersionDependency};

use super::*;

fn release(id: &str, requires: &[&str]) -> Release {
    let version = ContentVersion {
        id: format!("{id}-v"),
        project_id: Some(id.to_string()),
        name: None,
        version_number: "1".to_string(),
        content_type: ContentType::Mod,
        minecraft_versions: vec!["1.21.4".to_string()],
        loaders: vec!["fabric".to_string()],
        downloads: 0,
        date: None,
        changelog_url: None,
        files: vec![ContentFile {
            name: format!("{id}.jar"),
            url: "https://cdn.example/x.jar".to_string(),
            sha1: None,
            size: None,
            primary: true,
        }],
        changelog: None,
        channel: None,
        dependencies: requires
            .iter()
            .map(|id| VersionDependency {
                kind: DependencyKind::Required,
                project_id: Some((*id).to_string()),
                version_id: None,
            })
            .collect(),
    };
    release_of(Source::Modrinth, id.to_string(), id.to_string(), version).expect("a jar")
}

#[test]
fn quilt_also_takes_fabric_releases_and_vanilla_takes_none() {
    let loaders = accepted_loaders(Loader::Quilt);
    assert_eq!(loaders, ["quilt", "fabric"]);
    assert!(fits_any(&release("a", &[]).version, &loaders, "1.21.4"));
    assert!(!fits_any(&release("a", &[]).version, &accepted_loaders(Loader::Forge), "1.21.4"));
    assert!(!fits_any(&release("a", &[]).version, &loaders, "1.21.5"));
    assert!(accepted_loaders(Loader::Vanilla).is_empty());
}

fn installed(id: &str, name: &str, group: Group) -> Found {
    Found {
        file: ModFile {
            file_name: format!("{id}.jar"),
            enabled: true,
            name: name.to_string(),
            author: None,
            version: None,
            id: Some(id.to_string()),
            dependencies: Vec::new(),
            icon: None,
        },
        record: None,
        projects: vec![key(id)],
        group,
        update: None,
    }
}

/// An installed mod that moves onto a release requiring `requires`.
fn updating(id: &str, requires: &[&str]) -> Found {
    Found {
        update: Some(release(id, requires)),
        ..installed(id, id, Group::Ready)
    }
}

fn key(id: &str) -> (Source, String) {
    (Source::Modrinth, id.to_string())
}

fn missing(name: &str) -> Option<Reason> {
    Some(Reason::MissingDependency(name.to_string()))
}

#[test]
fn a_requirement_with_no_release_anywhere_down_the_chain_is_named() {
    let top = updating("top", &["lib"]);
    let mut answers = HashMap::from([(key("lib"), Lookup::Found(Box::new(release("lib", &["deep", "lib"]))))]);
    assert_eq!(unmet(&top, &[], &answers), None, "a project with no answer is installed already");
    answers.insert(key("deep"), Lookup::Missing("Deep".to_string()));
    assert_eq!(unmet(&top, &[], &answers), missing("Deep"));
    answers.insert(key("deep"), Lookup::Failed);
    assert_eq!(unmet(&top, &[], &answers), Some(Reason::LookupFailed));
    answers.insert(key("deep"), Lookup::OtherLoader);
    assert_eq!(unmet(&top, &[], &answers), None, "what another loader needs is not needed here");
}

#[test]
fn a_mod_is_not_ready_while_an_installed_mod_it_needs_cannot_move() {
    let none = HashMap::new();
    let mut mods = vec![
        updating("skyboxify", &["yacl"]),
        updating("addon", &["skyboxify"]),
        updating("alone", &[]),
        installed("yacl", "YACL", Group::Blocked),
    ];
    assert_eq!(unmet(&mods[0], &mods, &none), missing("YACL"));
    assert_eq!(unmet(&mods[1], &mods, &none), missing("YACL"), "through the mod between them");
    assert_eq!(unmet(&mods[2], &mods, &none), None);
    let answers = HashMap::from([(key("bridge"), Lookup::Found(Box::new(release("bridge", &["yacl"]))))]);
    assert_eq!(
        unmet(&updating("top", &["bridge"]), &mods, &answers),
        missing("YACL"),
        "through a dependency that would be added"
    );
    mods[3].group = Group::Ready;
    assert_eq!(unmet(&mods[0], &mods, &none), None);
}

#[test]
fn an_installed_dependency_takes_the_release_its_dependents_look_up_found() {
    let found = release("yacl", &[]);
    let take = |mods: &mut Vec<Found>, hashes: &HashMap<String, String>, minecraft: &str| {
        assert!(
            claim(mods, &key("yacl"), "unrelated", None, Some(&found), hashes, minecraft),
            "known by its project"
        );
        mods.pop().expect("the mod")
    };
    let none = HashMap::new();
    let mut mods = vec![installed("yacl", "YACL", Group::Blocked)];
    let moved = take(&mut mods, &none, "1.21.4");
    assert_eq!((moved.group, moved.update.as_ref()), (Group::Ready, Some(&found)));

    let mut mods = vec![installed("yacl", "YACL", Group::Undecided(Reason::Unlinked))];
    let moved = take(&mut mods, &none, "1.21.5");
    assert_eq!(moved.group, Group::Declares, "a build listed for another version is not Ready");
    assert!(moved.update.is_some());

    let mut same = found.clone();
    same.file.sha1 = Some("ABC".to_string());
    let hashes = HashMap::from([("yacl.jar".to_string(), "abc".to_string())]);
    let mut mods = vec![installed("yacl", "YACL", Group::Blocked)];
    assert!(claim(&mut mods, &key("yacl"), "", None, Some(&same), &hashes, "1.21.4"));
    assert_eq!(
        (&mods[0].group, &mods[0].update),
        (&Group::Ready, &None),
        "the jar already is that release"
    );
}

#[test]
fn a_requirement_from_the_other_platform_is_the_installed_mod_of_that_name_or_id() {
    let none = HashMap::new();
    let project = (Source::CurseForge, "306612".to_string());
    let fresh = || {
        vec![
            installed("sodium", "Sodium", Group::Ready),
            installed("fabric-api", "Fabric API", Group::Ready),
        ]
    };
    let named = |mods: &mut Vec<Found>, name: &str, slug: Option<&str>| claim(mods, &project, name, slug, None, &none, "1.21.4");
    let mut mods = fresh();
    assert!(named(&mut mods, "Something else", Some("fabric-api")), "its id is the project's slug");
    assert!(
        mods[1].projects.contains(&project),
        "so switching it off counts as leaving the requirement out"
    );
    assert!(named(&mut fresh(), "fabric api", None));
    assert!(!named(&mut fresh(), "Cloth Config", Some("cloth-config")));
    assert!(!named(&mut fresh(), "???", None), "a name with nothing to compare matches nothing");
}

#[test]
fn a_project_never_built_for_this_loader_belongs_to_another() {
    let fabric = [release("a", &[]).version];
    let loaders = |loader| accepted_loaders(loader);
    assert!(!is_for_other_loader(&fabric, &loaders(Loader::Fabric)));
    assert!(!is_for_other_loader(&fabric, &loaders(Loader::Quilt)));
    assert!(is_for_other_loader(&fabric, &loaders(Loader::NeoForge)));
    assert!(!is_for_other_loader(&[], &loaders(Loader::Fabric)), "a project with no builds is missing");
    let mut unnamed = fabric.clone();
    unnamed[0].loaders.clear();
    assert!(
        !is_for_other_loader(&unnamed, &loaders(Loader::NeoForge)),
        "a build that names no loader may be for this one"
    );
}
