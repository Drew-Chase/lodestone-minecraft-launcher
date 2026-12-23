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

#[test]
fn a_requirement_with_no_release_anywhere_down_the_chain_is_named() {
    let key = |id: &str| (Source::Modrinth, id.to_string());
    let top = release("top", &["lib"]);
    let mut answers = HashMap::from([(key("lib"), Some(Ok(release("lib", &["deep", "lib"]))))]);
    assert_eq!(unmet(&top, &answers), None, "a project with no answer is installed already");
    answers.insert(key("deep"), Some(Err("Deep".to_string())));
    assert_eq!(unmet(&top, &answers), Some(Reason::MissingDependency("Deep".to_string())));
    answers.insert(key("deep"), None);
    assert_eq!(unmet(&top, &answers), Some(Reason::LookupFailed));
}

#[test]
fn a_requirement_from_the_other_platform_is_the_installed_mod_of_that_name_or_id() {
    let installed = |id: &str, name: &str| Found {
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
        projects: vec![(Source::Modrinth, "P7dR8mSH".to_string())],
        group: Group::Ready,
        update: None,
    };
    let project = (Source::CurseForge, "306612".to_string());
    let mut mods = vec![installed("sodium", "Sodium"), installed("fabric-api", "Fabric API")];
    assert!(
        claim(&mut mods, &project, "Something else", Some("fabric-api")),
        "its id is the project's slug"
    );
    assert!(
        mods[1].projects.contains(&project),
        "so switching it off counts as leaving the requirement out"
    );
    assert!(claim(&mut mods, &project, "fabric api", None));
    assert!(!claim(&mut mods, &project, "Cloth Config", Some("cloth-config")));
    assert!(!claim(&mut mods, &project, "???", None), "a name with nothing to compare matches nothing");
}
