use super::*;

fn jar(id: &str, name: &str) -> ModFile {
    ModFile {
        file_name: format!("{id}.jar"),
        enabled: true,
        name: name.to_string(),
        author: None,
        version: None,
        id: Some(id.to_string()),
        dependencies: Vec::new(),
        icon: None,
    }
}

fn record(platform: Source, project: &str, file_name: &str, name: &str) -> ModSource {
    ModSource {
        instance: "survival".to_string(),
        platform: platform.key().to_string(),
        project_id: project.to_string(),
        version_id: "v".to_string(),
        version_number: None,
        name: name.to_string(),
        file_name: file_name.to_string(),
        sha1: None,
    }
}

fn called(name: &str, slug: Option<&str>) -> Named {
    Named {
        name: name.to_string(),
        slug: slug.map(str::to_string),
    }
}

#[test]
fn a_dependency_from_the_other_platform_counts_as_installed() {
    let files = [jar("appleskin", "AppleSkin"), jar("fabric-api", "Fabric API")];
    let records = [
        record(Source::CurseForge, "248787", "appleskin.jar", "AppleSkin"),
        record(Source::Modrinth, "P7dR8mSH", "fabric-api.jar", "Fabric API"),
    ];
    let found = |project: &str, source, known: Named| installed_as(project, source, Some(&known), &files, &records);

    let api = Some("fabric-api.jar".to_string());
    assert_eq!(found("306612", Source::CurseForge, called("Fabric API", None)), api, "by its name");
    assert_eq!(
        found("306612", Source::CurseForge, called("Renamed", Some("fabric-api"))),
        api,
        "by its id"
    );
    assert_eq!(found("1", Source::CurseForge, called("Cloth Config", Some("cloth-config"))), None);
}

#[test]
fn a_linked_jar_is_found_without_a_name_and_only_on_its_own_platform() {
    let files = [jar("lib", "Lib")];
    let records = [record(Source::Modrinth, "42", "lib.jar", "Lib")];
    assert_eq!(installed_as("42", Source::Modrinth, None, &files, &records), Some("lib.jar".to_string()));
    assert_eq!(installed_as("42", Source::CurseForge, None, &files, &records), None);
}
