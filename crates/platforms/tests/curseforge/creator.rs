use super::*;

/// The fields of a real `/mods/search?authorId=` answer that are read, for an author of three projects.
fn listed() -> Vec<Listed> {
    let project = |id: i64, name: &str, class: u32, authors: serde_json::Value| {
        serde_json::json!({
            "id": id, "name": name, "slug": name, "summary": "s", "classId": class, "downloadCount": 5, "authors": authors,
        })
    };
    let mezz = serde_json::json!({ "id": 7, "name": "mezz", "url": "https://www.curseforge.com/members/mezz", "avatarUrl": "https://x/a.png" });
    let other = serde_json::json!({ "id": 8, "name": "Other", "url": null });
    serde_json::from_value(serde_json::json!([
        project(1, "JEI", 6, serde_json::json!([mezz.clone()])),
        project(2, "Shared", 4471, serde_json::json!([other, mezz.clone()])),
        project(3, "Plugin", 5, serde_json::json!([mezz])),
    ]))
    .expect("the answer reads")
}

#[test]
fn an_author_is_read_from_the_projects_that_name_them() {
    let profile = profile_of(7, listed()).expect("the author is named");
    assert_eq!((profile.name.as_str(), profile.id.as_deref()), ("mezz", Some("7")));
    assert_eq!(profile.avatar_url.as_deref(), Some("https://x/a.png"));
    let projects: Vec<(&str, ContentType)> = profile
        .projects
        .iter()
        .map(|project| (project.name.as_str(), project.content_type))
        .collect();
    assert_eq!(
        projects,
        [("JEI", ContentType::Mod), ("Shared", ContentType::Modpack)],
        "a class the launcher does not list is left out"
    );
    assert!(profile.projects.iter().all(|project| project.author.as_deref() == Some("mezz")));
}

#[test]
fn an_author_no_project_names_is_not_found() {
    assert!(profile_of(9, listed()).is_none());
    assert!(profile_of(7, Vec::new()).is_none());
}
