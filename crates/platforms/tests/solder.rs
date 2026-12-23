use std::io::Write;

use zip::write::SimpleFileOptions;

use super::*;

/// The real `/modpack/tekkitmain` answer of Technic's Solder server, with its list of builds cut short. The newest build is
/// not the last one listed, and the recommended build is not the newest.
const PACK: &str = r#"{
    "id": 2,
    "name": "tekkitmain",
    "display_name": "Tekkit",
    "recommended": "1.2.9i",
    "latest": "1.2.10cx",
    "builds": ["1.0.2", "1.2.8d", "1.2.10cx", "1.2.9g", "1.2.9i"]
}"#;

/// A slice of the real Tekkit 1.2.9i build: it names no Forge version, and its loader's jar is in `basemods`.
const MANIFEST: &str = r#"{
    "minecraft": "1.6.4",
    "forge": null,
    "java": "",
    "memory": "0",
    "mods": [
        { "name": "applied-energistics", "version": "v14-finale3", "md5": "d41d8cd98f00b204e9800998ecf8427e",
          "url": "https://mirror-mods.technicpack.net/mods/applied-energistics/applied-energistics-v14-finale3.zip", "filesize": 1212676 },
        { "name": "forgemultipart", "version": "v1.0.0.250", "md5": "d41d8cd98f00b204e9800998ecf8427e",
          "url": "https://mirror-mods.technicpack.net/mods/forgemultipart/forgemultipart-v1.0.0.250.zip", "filesize": 766784 },
        { "name": "basemods", "version": "tekkitmain-v1.2.5", "md5": "d41d8cd98f00b204e9800998ecf8427e",
          "url": "https://mirror-mods.technicpack.net/mods/basemods/basemods-tekkitmain-v1.2.5.zip", "filesize": 1895106 }
    ]
}"#;

fn manifest(json: &str) -> SolderManifest {
    serde_json::from_str(json).expect("recorded manifest parses")
}

fn version() -> ContentVersion {
    ContentVersion {
        id: "1.2.9i".to_string(),
        project_id: Some("tekkitmain".to_string()),
        name: Some("1.2.9i".to_string()),
        version_number: "1.2.9i".to_string(),
        content_type: ContentType::Modpack,
        minecraft_versions: vec!["1.4.7".to_string()],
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

/// What the descriptor in Tekkit's `basemods` names.
fn forge_164() -> Described {
    Described {
        loader: Some("forge"),
        loader_version: Some("1.6.4-9.11.1.965".to_string()),
        minecraft: Some("1.6.4".to_string()),
    }
}

/// The bytes of a zip holding the given entries.
fn zip_of(entries: &[&str]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in entries {
        writer.start_file(*name, SimpleFileOptions::default()).expect("entry starts");
        writer.write_all(b"bytes").expect("entry writes");
    }
    writer.finish().expect("zip finishes").into_inner()
}

#[test]
fn the_recommended_build_is_first_then_the_newest_then_the_rest_from_the_end() {
    let pack: SolderPack = serde_json::from_str(PACK).expect("recorded pack parses");
    let listed = versions("tekkitmain", Some("1.4.7"), pack);
    let numbers: Vec<&str> = listed.iter().map(|version| version.version_number.as_str()).collect();
    assert_eq!(numbers, ["1.2.9i", "1.2.10cx", "1.2.9g", "1.2.8d", "1.0.2"]);
    assert_eq!(listed[0].project_id.as_deref(), Some("tekkitmain"));
    assert_eq!(listed[0].minecraft_versions, ["1.4.7"]);
    assert!(listed[0].files.is_empty(), "a Solder build's mods come from its manifest");
}

#[test]
fn a_server_that_singles_out_no_build_lists_the_last_one_first() {
    let pack: SolderPack = serde_json::from_str(r#"{ "builds": ["1.0.1", "1.0.2"] }"#).expect("pack parses");
    let numbers: Vec<String> = versions("pack", None, pack).into_iter().map(|version| version.version_number).collect();
    assert_eq!(numbers, ["1.0.2", "1.0.1"]);
}

#[test]
fn each_mod_is_an_archive_laid_over_the_instance() {
    let modpack = modpack_from("Tekkit".to_string(), None, &version(), manifest(MANIFEST), Some(forge_164()));
    assert!(modpack.files.is_empty(), "a Solder mod is a zip of folders, not a jar for mods/");
    assert_eq!(modpack.archives.len(), 3);
    let first = &modpack.archives[0];
    assert_eq!(first.name, "applied-energistics-v14-finale3.zip");
    assert_eq!(
        first.url,
        "https://mirror-mods.technicpack.net/mods/applied-energistics/applied-energistics-v14-finale3.zip"
    );
    assert_eq!(first.size, None, "Solder's size is not held against the zip");
    assert_eq!(
        (first.target.as_str(), first.prefix.as_str()),
        ("", ""),
        "the whole zip unpacks from the instance's root"
    );
    assert_eq!(
        modpack.overrides_skip,
        ["bin/modpack.jar", "bin/version.json"],
        "the loader is installed, not unpacked"
    );
}

#[test]
fn a_build_that_names_no_forge_takes_its_loader_from_the_descriptor() {
    let modpack = modpack_from(
        "Tekkit".to_string(),
        Some("1.4.7".to_string()),
        &version(),
        manifest(MANIFEST),
        Some(forge_164()),
    );
    assert_eq!(modpack.name, "Tekkit");
    assert_eq!(modpack.version.as_deref(), Some("1.2.9i"));
    assert_eq!(modpack.minecraft, "1.6.4", "the manifest's Minecraft version wins over the pack's");
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.6.4-9.11.1.965"));
}

#[test]
fn a_build_with_no_forge_and_no_descriptor_is_vanilla() {
    let modpack = modpack_from("Plain".to_string(), None, &version(), manifest(MANIFEST), None);
    assert_eq!(modpack.loader, None);
    assert_eq!(modpack.loader_version, None);
    assert_eq!(modpack.minecraft, "1.6.4");
    assert_eq!(modpack.archives.len(), 3, "its mods still unpack");
}

#[test]
fn a_forge_version_in_the_manifest_wins_and_takes_the_minecraft_version_in_front() {
    let json = MANIFEST.replace("\"forge\": null", "\"forge\": \"9.11.1.1345\"");
    let modpack = modpack_from("Tekkit".to_string(), None, &version(), manifest(&json), Some(forge_164()));
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.6.4-9.11.1.1345"));
    let blank = MANIFEST.replace("\"forge\": null", "\"forge\": \"  \"");
    assert_eq!(named_forge(&manifest(&blank)), None, "a blank Forge version names none");
}

#[test]
fn a_manifest_without_minecraft_takes_the_descriptors_then_the_packs() {
    let json = MANIFEST.replace("\"minecraft\": \"1.6.4\",", "");
    let described = modpack_from(
        "Tekkit".to_string(),
        Some("1.4.7".to_string()),
        &version(),
        manifest(&json),
        Some(forge_164()),
    );
    assert_eq!(described.minecraft, "1.6.4");
    let plain = modpack_from("Tekkit".to_string(), Some("1.4.7".to_string()), &version(), manifest(&json), None);
    assert_eq!(plain.minecraft, "1.4.7");
}

#[test]
fn the_mods_named_like_the_loader_are_asked_first() {
    let mods = manifest(MANIFEST).mods;
    assert_eq!(
        probe_order(&mods),
        [2, 1, 0],
        "basemods, then the name that hints at Forge, then the rest"
    );
    let named = |names: &[&str]| -> Vec<SolderMod> {
        names
            .iter()
            .map(|name| SolderMod {
                name: Some(name.to_string()),
                url: format!("https://solder.test/{name}.zip"),
            })
            .collect()
    };
    // The 1.12.2 Pack keeps its loader in a mod named after itself, and Tekkit 2 in one named forge.
    assert_eq!(
        probe_order(&named(&["additionalbanners", "forgelin", "the-1.12.2-pack-core", "zettaindustries"])),
        [1, 2, 0, 3]
    );
    assert_eq!(probe_order(&named(&["additionalbanners", "forgelin", "forge"])), [2, 1, 0]);
}

#[test]
fn the_end_of_a_zip_says_whether_it_holds_a_descriptor() {
    assert!(names_descriptor(&zip_of(&["bin/modpack.jar"])));
    assert!(names_descriptor(&zip_of(&["config/a.cfg", "bin/version.json"])));
    assert!(!names_descriptor(&zip_of(&["mods/a.jar", "config/a.cfg"])));
    assert!(!names_descriptor(b""));
    // The names are in the list at the end of the zip, which is all that is asked of the server.
    let zip = zip_of(&["mods/a.jar", "bin/modpack.jar"]);
    assert!(names_descriptor(&zip[zip.len() - 120..]));
}
