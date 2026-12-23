use super::*;

fn read_project(json: serde_json::Value) -> Project {
    serde_json::from_value(json).expect("the project reads")
}

#[test]
fn a_project_of_either_api_version_reads_the_same() {
    let v2 = read_project(serde_json::json!({
        "id": "A", "slug": "sodium", "title": "Sodium", "description": "Fast", "project_type": "mod", "loaders": ["fabric"], "downloads": 9,
        "gallery": [{ "url": "https://x/1.png", "featured": false }, { "url": "https://x/2.png", "featured": true }],
    }));
    let v3 = read_project(serde_json::json!({
        "id": "A", "slug": "sodium", "name": "Sodium", "summary": "Fast", "description": "The long text", "project_types": ["mod"],
        "loaders": ["fabric"], "downloads": 9,
        "gallery": [{ "url": "https://x/1.png", "featured": false }, { "url": "https://x/2.png", "featured": true }],
    }));
    let (v2, v3) = (v2.into_result("CaffeineMC").expect("a mod"), v3.into_result("CaffeineMC").expect("a mod"));
    assert_eq!(v2, v3);
    assert_eq!(v2.banner_url.as_deref(), Some("https://x/2.png"));
    assert_eq!((v2.description.as_str(), v2.content_type), ("Fast", ContentType::Mod));
}

#[test]
fn a_mod_that_only_runs_as_a_datapack_is_one_and_an_unknown_type_is_left_out() {
    let content = |kind: &str, loaders: &[&str]| {
        read_project(serde_json::json!({ "id": "A", "title": "T", "project_type": kind, "loaders": loaders })).content()
    };
    assert_eq!(content("mod", &["datapack"]), Some(ContentType::DataPack));
    assert_eq!(content("mod", &["datapack", "fabric"]), Some(ContentType::Mod));
    assert_eq!(content("resourcepack", &["minecraft"]), Some(ContentType::ResourcePack));
    assert_eq!(content("minecraft_java_server", &[]), None);
}

#[test]
fn a_name_cannot_leave_its_place_in_the_address() {
    assert_eq!(address("https://x/user", "jelly_squid-3"), "https://x/user/jelly_squid-3");
    assert_eq!(address("https://x/user", "../a b?c"), "https://x/user/%2E%2E%2Fa%20b%3Fc");
}
