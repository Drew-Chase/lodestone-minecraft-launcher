use lodestone_loaders::ModDependency;
use lodestone_platforms::{ContentType, DependencyKind, VersionDependency};

use super::*;

const TARGET: &str = "1.21.4";

fn jar(id: &str) -> ModFile {
    ModFile {
        file_name: format!("{id}.jar"),
        enabled: true,
        name: id.to_string(),
        author: None,
        version: Some("1.0".to_string()),
        id: Some(id.to_string()),
        dependencies: Vec::new(),
        icon: None,
    }
}

fn needs(mut file: ModFile, id: &str, range: Option<&str>) -> ModFile {
    file.dependencies.push(ModDependency {
        id: id.to_string(),
        kind: ModDependencyKind::Required,
        version_range: range.map(str::to_string),
    });
    file
}

fn off(mut file: ModFile) -> ModFile {
    file.file_name.push_str(".disabled");
    file.enabled = false;
    file
}

fn record(id: &str, source: Source) -> ModSource {
    ModSource {
        instance: "i".to_string(),
        platform: source.key().to_string(),
        project_id: format!("p-{id}"),
        version_id: "old".to_string(),
        version_number: None,
        name: format!("Project {id}"),
        file_name: format!("{id}.jar"),
        sha1: None,
    }
}

/// A release of the project `p-<id>` that requires the projects `requires`.
fn version(id: &str, requires: &[&str]) -> ContentVersion {
    ContentVersion {
        id: format!("{id}-new"),
        project_id: Some(format!("p-{id}")),
        name: None,
        version_number: "2.0".to_string(),
        content_type: ContentType::Mod,
        minecraft_versions: vec![TARGET.to_string()],
        loaders: vec!["fabric".to_string()],
        downloads: 0,
        date: None,
        changelog_url: None,
        files: vec![ContentFile {
            name: format!("{id}-2.0.jar"),
            url: format!("https://cdn.example/{id}.jar"),
            sha1: Some(format!("new-{id}")),
            size: None,
            primary: true,
        }],
        changelog: None,
        channel: None,
        dependencies: requires
            .iter()
            .map(|id| VersionDependency {
                kind: DependencyKind::Required,
                project_id: Some(format!("p-{id}")),
                version_id: None,
            })
            .collect(),
    }
}

/// Modrinth knows the jars `known` by the hash `sha-<id>`, and has a release for the target for `latest`.
fn modrinth(known: &[&str], latest: Vec<(&str, ContentVersion)>) -> Answers {
    Answers {
        modrinth: Some(ModrinthAnswers {
            known: known.iter().map(|id| (format!("sha-{id}"), version(id, &[]))).collect(),
            latest: latest.into_iter().map(|(id, version)| (format!("sha-{id}"), version)).collect(),
        }),
        curseforge: CurseForgeAnswers::Answered(HashMap::new()),
    }
}

fn found(file: ModFile, answers: &Answers) -> Found {
    let sha1 = format!("sha-{}", file.id.clone().unwrap_or_default());
    classify(file, None, Some(&sha1), answers, TARGET)
}

fn dependency(id: &str, requires: &[&str]) -> Release {
    release_of(Source::Modrinth, format!("p-{id}"), id.to_string(), version(id, requires)).expect("a jar to install")
}

#[test]
fn a_mod_with_a_release_is_ready_and_one_without_is_blocked() {
    let answers = modrinth(&["a", "b"], vec![("a", version("a", &[]))]);
    let ready = found(jar("a"), &answers);
    assert_eq!(ready.group, Group::Ready);
    assert_eq!(ready.update.map(|release| release.version.id).as_deref(), Some("a-new"));
    assert_eq!(found(jar("b"), &answers).group, Group::Blocked);
}

#[test]
fn a_jar_that_already_is_the_release_is_ready_with_nothing_to_install() {
    let mut same = version("a", &[]);
    same.files[0].sha1 = Some("SHA-a".to_string());
    let kept = found(jar("a"), &modrinth(&["a"], vec![("a", same)]));
    assert_eq!((kept.group, kept.update), (Group::Ready, None));
}

#[test]
fn the_range_a_jar_declares_decides_what_no_release_covers() {
    let answers = modrinth(&["linked"], Vec::new());
    let range = |id: &str, range: &str| found(needs(jar(id), "minecraft", Some(range)), &answers).group;
    assert_eq!(range("linked", ">=1.21"), Group::Declares);
    assert_eq!(range("linked", "1.20.x"), Group::Blocked, "its platform answered");
    assert_eq!(range("local", ">=1.21"), Group::Declares);
    assert_eq!(range("local", "1.20.x"), Group::Undecided(Reason::Excluded));
    assert_eq!(found(jar("local"), &answers).group, Group::Undecided(Reason::Unlinked));
}

#[test]
fn a_failed_lookup_or_a_missing_key_is_never_called_blocked() {
    let down = Answers {
        modrinth: None,
        curseforge: CurseForgeAnswers::Failed,
    };
    assert_eq!(found(jar("a"), &down).group, Group::Undecided(Reason::LookupFailed));
    let on_curseforge = |answers: &CurseForgeAnswers| {
        let answers = Answers {
            curseforge: answers.clone(),
            ..modrinth(&[], Vec::new())
        };
        classify(jar("a"), Some(record("a", Source::CurseForge)), Some("sha-a"), &answers, TARGET).group
    };
    assert_eq!(on_curseforge(&CurseForgeAnswers::NoKey), Group::Undecided(Reason::NoKey));
    assert_eq!(on_curseforge(&CurseForgeAnswers::Failed), Group::Undecided(Reason::LookupFailed));
    let unanswered = CurseForgeAnswers::Answered(HashMap::new());
    assert_eq!(on_curseforge(&unanswered), Group::Undecided(Reason::LookupFailed));
    let none = CurseForgeAnswers::Answered(HashMap::from([("p-a".to_string(), None)]));
    assert_eq!(on_curseforge(&none), Group::Blocked);
}

#[test]
fn a_curseforge_mod_takes_its_own_release_first_and_modrinths_when_it_has_none() {
    let mut answers = modrinth(&["a"], vec![("a", version("a", &[]))]);
    let take = |answers: &Answers| {
        classify(jar("a"), Some(record("a", Source::CurseForge)), Some("sha-a"), answers, TARGET)
            .update
            .map(|release| release.source)
    };
    answers.curseforge = CurseForgeAnswers::Answered(HashMap::from([("p-a".to_string(), Some(version("a", &[])))]));
    assert_eq!(take(&answers), Some(Source::CurseForge));
    answers.curseforge = CurseForgeAnswers::Answered(HashMap::from([("p-a".to_string(), None)]));
    assert_eq!(take(&answers), Some(Source::Modrinth));
}

#[test]
fn a_release_whose_file_name_leaves_the_folder_is_not_offered() {
    let mut bad = version("a", &[]);
    bad.files[0].name = "../a.jar".to_string();
    assert!(release_of(Source::Modrinth, "p".to_string(), "a".to_string(), bad).is_none());
}

#[test]
fn nothing_changes_until_every_mod_has_a_choice() {
    let answers = modrinth(&["a", "b"], vec![("a", version("a", &[]))]);
    let scan = Scan {
        mods: vec![found(jar("a"), &answers), found(jar("b"), &answers), found(jar("local"), &answers)],
        dependencies: Vec::new(),
    };
    let mut choices = scan.defaults();
    assert_eq!(scan.undecided(&choices), 1);
    assert!(scan.changes(&choices).is_none());
    choices.insert("local.jar".to_string(), Choice::Take);
    let changes = scan.changes(&choices).expect("every mod has a choice");
    assert_eq!(changes.disable, ["b.jar"]);
    assert_eq!(changes.install.len(), 1);
    assert_eq!(changes.install[0].replaces.as_deref(), Some("a.jar"));
}

#[test]
fn a_mod_that_is_off_never_blocks_and_stays_off() {
    let answers = modrinth(&["a"], vec![("a", version("a", &["lib"]))]);
    let scan = Scan {
        mods: vec![found(off(jar("a")), &answers), found(off(jar("local")), &answers)],
        dependencies: vec![dependency("lib", &[])],
    };
    assert!(scan.all_ready());
    let changes = scan.changes(&scan.defaults()).expect("nothing to decide");
    assert_eq!(changes.install.len(), 1, "a mod that is off brings no dependency");
    assert_eq!(changes.install[0].file_name(), "a-2.0.jar.disabled");
    assert!(changes.disable.is_empty());
}

#[test]
fn only_the_dependencies_of_the_mods_taken_are_installed_and_theirs_in_turn() {
    let answers = modrinth(&["a", "b"], vec![("a", version("a", &["lib"])), ("b", version("b", &["other"]))]);
    let scan = Scan {
        mods: vec![found(jar("a"), &answers), found(jar("b"), &answers)],
        dependencies: vec![dependency("lib", &["deep"]), dependency("deep", &["lib"]), dependency("other", &[])],
    };
    let mut choices = scan.defaults();
    choices.insert("b.jar".to_string(), Choice::Disable);
    let changes = scan.changes(&choices).expect("decided");
    let names: Vec<&str> = changes.install.iter().map(|install| install.release.name.as_str()).collect();
    assert_eq!(names, ["a", "lib", "deep"]);
}

#[test]
fn switching_off_a_mod_another_needs_is_reported() {
    let answers = modrinth(&["lib", "a"], vec![("a", version("a", &[]))]);
    let scan = Scan {
        mods: vec![found(jar("lib"), &answers), found(needs(jar("a"), "lib", None), &answers)],
        dependencies: Vec::new(),
    };
    assert_eq!(scan.broken(&scan.defaults()), [("lib".to_string(), vec!["a".to_string()])]);
}

#[test]
fn an_unattended_update_switches_off_what_is_not_ready_and_whatever_needs_it() {
    let answers = modrinth(&["lib", "a", "b"], vec![("a", version("a", &[])), ("b", version("b", &[]))]);
    let scan = Scan {
        mods: vec![
            found(jar("lib"), &answers),
            found(needs(jar("a"), "lib", None), &answers),
            found(needs(jar("b"), "a", None), &answers),
            found(jar("local"), &answers),
        ],
        dependencies: Vec::new(),
    };
    let choices = scan.disable_unready().expect("every platform answered");
    assert!(choices.values().all(|choice| *choice == Choice::Disable), "{choices:?}");
    assert!(scan.broken(&choices).is_empty());

    let down = Answers {
        modrinth: None,
        curseforge: CurseForgeAnswers::Failed,
    };
    let failed = Scan {
        mods: vec![found(jar("a"), &down)],
        dependencies: Vec::new(),
    };
    assert!(failed.disable_unready().is_none());
}
