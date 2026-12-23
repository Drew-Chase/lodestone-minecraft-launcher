use super::*;

/// A `/search` answer: one hit with its slug, page and picture.
const SEARCH: &str = r#"{
    "modpacks": [
        { "id": "42", "name": "Hexxit", "slug": "hexxit", "url": "https://www.technicpack.net/modpack/hexxit",
          "iconUrl": "https://icon.test/hexxit.png" }
    ]
}"#;

/// A `/modpack/{slug}` answer for a pack that ships as a zip.
const PACK: &str = r#"{
    "name": "hexxit",
    "displayName": "Hexxit",
    "user": "Technic",
    "description": "Adventure awaits",
    "installs": 1234,
    "minecraft": "1.7.10",
    "version": "1.0.2",
    "url": "https://mirror.test/hexxit-1.0.2.zip",
    "solder": null,
    "icon": { "url": "https://icon.test/hexxit.png", "md5": "d41d8cd98f00b204e9800998ecf8427e" },
    "platformUrl": "https://www.technicpack.net/modpack/hexxit"
}"#;

fn pack() -> TechnicModpack {
    serde_json::from_str(PACK).expect("recorded pack parses")
}

#[test]
fn every_request_names_the_launcher() {
    assert_eq!(
        build_url("https://api.technicpack.net/modpack/hexxit"),
        "https://api.technicpack.net/modpack/hexxit?build=lodestone"
    );
    assert_eq!(
        build_url("https://api.technicpack.net/search?q=sky"),
        "https://api.technicpack.net/search?q=sky&build=lodestone"
    );
}

#[test]
fn search_hits_map_onto_results() {
    let hits: TechnicHits = serde_json::from_str(SEARCH).expect("recorded search parses");
    let results: Vec<SearchResult> = hits.modpacks.into_iter().map(hit_to_result).collect();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, "hexxit");
    assert_eq!(results[0].name, "Hexxit");
    assert_eq!(results[0].web_url.as_deref(), Some("https://www.technicpack.net/modpack/hexxit"));
    assert_eq!(results[0].icon_url.as_deref(), Some("https://icon.test/hexxit.png"));
}

#[test]
fn a_pack_record_maps_onto_its_details() {
    let details = details_of("hexxit", pack());
    assert_eq!(details.name, "Hexxit");
    assert_eq!(details.author.as_deref(), Some("Technic"));
    assert_eq!(details.downloads, 1234);
    assert_eq!(details.icon_url.as_deref(), Some("https://icon.test/hexxit.png"));
    assert_eq!(details.web_url.as_deref(), Some("https://www.technicpack.net/modpack/hexxit"));
}

#[test]
fn a_zip_pack_has_one_version_that_is_its_zip() {
    let versions = zip_versions("hexxit", &pack());
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].version_number, "1.0.2");
    assert_eq!(versions[0].files[0].name, "hexxit-1.0.2.zip");
    assert_eq!(versions[0].files[0].url, "https://mirror.test/hexxit-1.0.2.zip");
}

#[test]
fn the_file_name_is_the_last_part_of_a_url() {
    assert_eq!(file_name("https://solder.test/mods/mod-1.0.jar"), "mod-1.0.jar");
    assert_eq!(file_name("plain"), "plain");
    assert_eq!(file_name("https://solder.test/mods/mod.jar?raw=true#top"), "mod.jar");
    assert_eq!(file_name("https://solder.test/mods/"), "", "a url that ends in a slash names no file");
}

#[test]
fn a_pack_with_an_empty_solder_address_is_a_zip_pack() {
    let none: TechnicModpack = serde_json::from_str(PACK).expect("recorded pack parses");
    assert_eq!(none.solder(), None);
    let empty: TechnicModpack = serde_json::from_str(&PACK.replace("\"solder\": null", "\"solder\": \"\"")).expect("pack parses");
    assert_eq!(empty.solder(), None, "an empty address is no Solder server");
    let solder: TechnicModpack =
        serde_json::from_str(&PACK.replace("\"solder\": null", "\"solder\": \"https://solder.technicpack.net/api/\"")).expect("pack parses");
    assert_eq!(solder.solder(), Some("https://solder.technicpack.net/api/"));
}
