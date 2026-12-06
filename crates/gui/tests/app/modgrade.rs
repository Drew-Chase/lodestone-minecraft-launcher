use lodestone_modgrade::{FileResult, Project, Security};

use super::*;

fn record(platform: &str, project_id: &str, sha1: Option<&str>) -> ModSource {
    ModSource {
        instance: "i".to_owned(),
        platform: platform.to_owned(),
        project_id: project_id.to_owned(),
        version_id: "v".to_owned(),
        version_number: None,
        name: "n".to_owned(),
        file_name: "a.jar".to_owned(),
        sha1: sha1.map(str::to_owned),
    }
}

fn project(security: Security) -> Project {
    Project {
        id: String::new(),
        slug: String::new(),
        title: String::new(),
        url: "https://modgrade.com/minecraft/mods/a".to_owned(),
        security,
        malware_platforms: Vec::new(),
        malware_confirmed: None,
        malware_scope: None,
        coverage: None,
        modrinth_id: Some("AANobbMI".to_owned()),
        curseforge_id: None,
        reasons: Vec::new(),
        checked_at: None,
    }
}

fn answer(query: &Query, found: bool, project_security: Option<Security>, file: Option<Security>) -> (String, Answer) {
    let key = query.key();
    let answer = Answer {
        query: key.clone(),
        found,
        project: project_security.map(project),
        malware_on_this_platform: None,
        file: file.map(|result| FileResult { sha1: String::new(), result }),
    };
    (key, answer)
}

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn a_subject_asks_by_hash_and_by_project() {
    let modrinth = Subject::of("a.jar".into(), Some(&record("modrinth", "AANobbMI", Some(HASH))), None);
    assert_eq!(modrinth.file, Some(Query::Sha1(HASH.into())));
    assert_eq!(modrinth.project, Some(Query::Modrinth("AANobbMI".into())));
    let curseforge = Subject::of("b.jar".into(), Some(&record("curseforge", "394468", None)), Some(HASH));
    assert_eq!(curseforge.project, Some(Query::CurseForge(394468)));
    assert_eq!(curseforge.file, Some(Query::Sha1(HASH.into())));
    let bare = Subject::of("c.jar".into(), None, None);
    assert_eq!((bare.file, bare.project), (None, None));
}

#[test]
fn the_files_own_answer_wins_over_its_projects() {
    let subject = Subject::of("a.jar".into(), Some(&record("modrinth", "AANobbMI", Some(HASH))), None);
    let answers: HashMap<String, Answer> = [
        answer(
            subject.file.as_ref().expect("a hash"),
            true,
            Some(Security::Malware),
            Some(Security::Malware),
        ),
        answer(subject.project.as_ref().expect("a project"), true, Some(Security::Passed), None),
    ]
    .into_iter()
    .collect();
    let grade = subject.grade(&answers).expect("a grade");
    assert_eq!(grade.security, Security::Malware);
    assert!(grade.for_file && grade.confirmed);
}

#[test]
fn an_unknown_file_falls_back_to_its_project_and_nothing_known_gives_no_grade() {
    let subject = Subject::of("a.jar".into(), Some(&record("modrinth", "AANobbMI", Some(HASH))), None);
    let answers: HashMap<String, Answer> = [
        answer(subject.file.as_ref().expect("a hash"), false, None, None),
        answer(subject.project.as_ref().expect("a project"), true, Some(Security::Warning), None),
    ]
    .into_iter()
    .collect();
    let grade = subject.grade(&answers).expect("a grade");
    assert_eq!((grade.security, grade.for_file), (Security::Warning, false));
    assert_eq!(subject.grade(&HashMap::new()), None);
}

#[test]
fn a_file_answer_about_another_project_gives_way_to_the_records_project() {
    let subject = Subject::of("a.jar".into(), Some(&record("modrinth", "AANobbMI", Some(HASH))), None);
    let (file_key, mut stranger) = answer(
        subject.file.as_ref().expect("a hash"),
        true,
        Some(Security::Passed),
        Some(Security::Passed),
    );
    if let Some(project) = stranger.project.as_mut() {
        project.modrinth_id = None;
        project.url = "https://modgrade.com/minecraft/tool/someone-else".to_owned();
    }
    let answers: HashMap<String, Answer> = [
        (file_key, stranger),
        answer(subject.project.as_ref().expect("a project"), true, Some(Security::Warning), None),
    ]
    .into_iter()
    .collect();
    let grade = subject.grade(&answers).expect("a grade");
    assert_eq!((grade.security, grade.for_file), (Security::Warning, false));
}

#[test]
fn the_link_goes_to_the_exact_file_only_when_modgrade_checked_it() {
    let subject = Subject::of("a.jar".into(), Some(&record("modrinth", "AANobbMI", Some(HASH))), None);
    let project_answer = answer(subject.project.as_ref().expect("a project"), true, Some(Security::Passed), None);

    let checked: HashMap<String, Answer> = [
        answer(
            subject.file.as_ref().expect("a hash"),
            true,
            Some(Security::Passed),
            Some(Security::Passed),
        ),
        project_answer.clone(),
    ]
    .into_iter()
    .map(|(key, mut answer)| {
        if let Some(file) = answer.file.as_mut() {
            file.sha1 = HASH.to_owned();
        }
        (key, answer)
    })
    .collect();
    assert_eq!(
        subject.grade(&checked).expect("a grade").file,
        FileCheck::Checked(format!("https://modgrade.com/file/{HASH}"))
    );

    let pending: HashMap<String, Answer> = [
        answer(
            subject.file.as_ref().expect("a hash"),
            true,
            Some(Security::NotChecked),
            Some(Security::NotChecked),
        ),
        project_answer.clone(),
    ]
    .into_iter()
    .collect();
    assert_eq!(subject.grade(&pending).expect("a grade").file, FileCheck::NotChecked);

    let unknown: HashMap<String, Answer> = [answer(subject.file.as_ref().expect("a hash"), false, None, None), project_answer]
        .into_iter()
        .collect();
    assert_eq!(subject.grade(&unknown).expect("a grade").file, FileCheck::NotScanned);
}
