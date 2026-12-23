use super::*;

/// Recorded real `/public/modpack/search/5?term=ocean` response — ids only.
const SEARCH: &str = r#"{ "status": "success", "packs": [128, 91], "curseforge": [1198207], "count": 7, "updated": 1792436377 }"#;

/// Recorded real `/public/modpack/128` response (truncated to the fields
/// this crate consumes).
const PACK: &str = r#"{
    "status": "success",
    "id": 128,
    "name": "FTB OceanBlock 2",
    "slug": "ftb-oceanblock-2",
    "description": "A long description",
    "synopsis": "A short one",
    "installs": 123456,
    "art": [ { "url": "https://cdn.feed-the-beast.com/packs/128/art.png", "width": 400, "height": 400 } ],
    "versions": [
        { "id": 100028, "name": "1.0.0", "type": "release" },
        { "id": 100030, "name": "1.0.1", "type": "release" }
    ]
}"#;

/// Recorded real `/public/modpack/128/100028` response (truncated).
const VERSION: &str = r#"{
    "status": "success",
    "id": 100028,
    "name": "1.0.0",
    "type": "release",
    "targets": [
        { "name": "minecraft", "version": "1.21.1", "type": "game" },
        { "name": "neoforge", "version": "21.1.115", "type": "modloader" }
    ],
    "files": [
        {
            "id": 3483744921,
            "path": "./kubejs",
            "url": "https://files.feed-the-beast.com/blob/1d/1d1a.txt",
            "sha1": "3e56c097",
            "size": 1203,
            "name": "README.txt"
        },
        {
            "id": 3483744922,
            "path": "./",
            "url": "https://files.feed-the-beast.com/blob/2e/2e2b.txt",
            "sha1": "aaaa",
            "size": 42,
            "name": "options.txt"
        }
    ]
}"#;

#[test]
fn the_search_payload_yields_pack_ids() {
    let hits: FtbSearchResponse = serde_json::from_str(SEARCH).expect("recorded payload parses");
    assert_eq!(hits.ids, [128, 91]);
}

#[test]
fn the_pack_payload_maps_onto_details() {
    let pack: FtbPack = serde_json::from_str(PACK).expect("recorded payload parses");
    let details = pack.into_details();
    assert_eq!(details.id, "128");
    assert_eq!(details.slug.as_deref(), Some("ftb-oceanblock-2"));
    assert_eq!(details.name, "FTB OceanBlock 2");
    assert_eq!(details.summary, "A short one");
    assert_eq!(details.description.as_deref(), Some("A long description"));
    assert_eq!(details.downloads, 123456);
    assert_eq!(details.icon_url.as_deref(), Some("https://cdn.feed-the-beast.com/packs/128/art.png"));
    assert!(
        details
            .web_url
            .is_some_and(|url| url.starts_with("https://www.feed-the-beast.com/modpacks/"))
    );
}

#[test]
fn version_targets_split_minecraft_from_loaders() {
    let version: FtbVersion = serde_json::from_str(VERSION).expect("recorded payload parses");
    let (minecraft_versions, loaders) = version_targets(&version);
    assert_eq!(minecraft_versions, ["1.21.1"]);
    assert_eq!(loaders, ["neoforge"]);
}

#[test]
fn version_files_map_to_destinations_under_their_paths() {
    let version: FtbVersion = serde_json::from_str(VERSION).expect("recorded payload parses");
    let destinations: Vec<String> = version
        .files
        .into_iter()
        .filter_map(|file| {
            let name = file.name?;
            let directory = file.path.unwrap_or_default();
            let directory = directory.trim_start_matches("./").trim_matches('/');
            Some(if directory.is_empty() { name } else { format!("{directory}/{name}") })
        })
        .collect();
    assert_eq!(destinations, ["kubejs/README.txt", "options.txt"]);
}

/// The versions of the real `/public/modpack/126` answer (FTB Presents Direwolf20 1.20), cut to four: FTB lists them oldest
/// first, and a beta may be the newest.
const LISTED: &str = r#"[
    { "id": 11614, "name": "1.0.0", "type": "release", "updated": 1696353509,
      "targets": [ { "name": "minecraft", "version": "1.20.1", "type": "game" }, { "name": "neoforge", "version": "47.1.76", "type": "modloader" } ] },
    { "id": 11655, "name": "1.0.1", "type": "release", "updated": 1696440871, "targets": [] },
    { "id": 12691, "name": "1.16.1", "type": "release", "updated": 1741881037, "targets": [] },
    { "id": 100221, "name": "1.17.1", "type": "beta", "updated": 1795611002, "targets": [] }
]"#;

fn listed(json: &str) -> Vec<ContentVersion> {
    listed_versions("126", serde_json::from_str(json).expect("recorded versions parse"))
}

fn version_of(json: &str) -> FtbVersion {
    serde_json::from_str(json).expect("recorded payload parses")
}

fn content_version() -> ContentVersion {
    listed(LISTED).remove(0)
}

#[test]
fn a_packs_versions_are_listed_newest_first() {
    let versions = listed(LISTED);
    let numbers: Vec<&str> = versions.iter().map(|version| version.version_number.as_str()).collect();
    assert_eq!(numbers, ["1.17.1", "1.16.1", "1.0.1", "1.0.0"], "FTB lists them oldest first");
    assert_eq!(versions[0].id, "100221");
    assert_eq!(versions[0].project_id.as_deref(), Some("126"));
    let oldest = &versions[3];
    assert_eq!(oldest.minecraft_versions, ["1.20.1"]);
    assert_eq!(oldest.loaders, ["neoforge"]);
}

#[test]
fn each_version_carries_its_channel_and_the_day_it_was_published() {
    let versions = listed(LISTED);
    assert_eq!(versions[0].channel, Some(Channel::Beta));
    assert_eq!(versions[1].channel, Some(Channel::Release));
    assert_eq!(versions[3].date.as_deref(), Some("2023-10-03T17:18:29Z"));
    let odd = listed(r#"[{ "id": 1, "name": "1.0.0", "type": "archived" }, { "id": 2, "name": "1.0.1", "type": "Alpha" }]"#);
    assert_eq!(odd[0].channel, Some(Channel::Alpha), "the channel is read whatever its case");
    assert_eq!(odd[1].channel, None, "a channel FTB does not name is left unsaid");
    assert_eq!(odd[1].date, None);
}

#[test]
fn versions_put_in_order_by_time_when_the_list_is_not() {
    let shuffled = r#"[
        { "id": 3, "name": "1.2.0", "updated": 300 },
        { "id": 1, "name": "1.0.0", "updated": 100 },
        { "id": 2, "name": "1.1.0", "updated": 200 }
    ]"#;
    let numbers: Vec<String> = listed(shuffled).into_iter().map(|version| version.version_number).collect();
    assert_eq!(numbers, ["1.2.0", "1.1.0", "1.0.0"]);
    // Without a time on every version, the list is only turned round.
    let untimed = r#"[{ "id": 1, "name": "1.0.0" }, { "id": 2, "name": "1.1.0", "updated": 5 }]"#;
    let numbers: Vec<String> = listed(untimed).into_iter().map(|version| version.version_number).collect();
    assert_eq!(numbers, ["1.1.0", "1.0.0"]);
}

#[test]
fn a_forge_target_takes_its_minecraft_version_in_front() {
    let forge = version_of(
        r#"{ "id": 100029, "name": "1.0.1", "type": "release", "files": [],
            "targets": [ { "name": "minecraft", "version": "1.12.2", "type": "game" },
                         { "name": "forge", "version": "14.23.5.2860", "type": "modloader" } ] }"#,
    );
    assert_eq!(loader_of(&forge).expect("a known loader"), Some("forge"));
    assert_eq!(loader_version_of(&forge, Some("forge"), "1.12.2").as_deref(), Some("1.12.2-14.23.5.2860"));
    let neoforge = version_of(VERSION);
    assert_eq!(
        loader_version_of(&neoforge, Some("neoforge"), "1.21.1").as_deref(),
        Some("21.1.115"),
        "a NeoForge version is its own id"
    );
}

#[test]
fn a_version_maps_onto_its_modpack() {
    let modpack = modpack_from("FTB OceanBlock 2".to_string(), &content_version(), version_of(VERSION)).expect("the version maps");
    assert_eq!(modpack.name, "FTB OceanBlock 2");
    assert_eq!(modpack.version.as_deref(), Some("1.17.1"));
    assert_eq!(modpack.minecraft, "1.21.1");
    assert_eq!(modpack.loader, Some("neoforge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("21.1.115"));
    let paths: Vec<&str> = modpack.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["kubejs/README.txt", "options.txt"]);
    assert_eq!(modpack.files[0].url, "https://files.feed-the-beast.com/blob/1d/1d1a.txt");
    assert_eq!(modpack.files[0].size, Some(1203));
}

#[test]
fn a_loader_the_launcher_cannot_install_stops_the_install_by_name() {
    let json = VERSION.replace("\"name\": \"neoforge\"", "\"name\": \"Rift\"");
    let error = modpack_from("Pack".to_string(), &content_version(), version_of(&json)).expect_err("an unknown loader");
    assert!(
        matches!(&error, PlatformError::UnknownLoader { loader, .. } if loader == "Rift"),
        "{error}"
    );
    assert!(error.to_string().contains("Rift"), "{error}");
}

#[test]
fn a_version_with_no_modloader_target_is_vanilla() {
    let json = r#"{ "id": 1, "name": "1.0.0", "targets": [ { "name": "minecraft", "version": "1.21.1", "type": "game" } ], "files": [] }"#;
    let modpack = modpack_from("Pack".to_string(), &content_version(), version_of(json)).expect("the version maps");
    assert_eq!(modpack.loader, None);
    assert_eq!(modpack.loader_version, None);
}

/// A version whose files are, in turn: one only a server runs, one FTB hosts, one it leaves to CurseForge (as the real
/// answers write the ids, as text), and one with no address and no ids.
const FILES: &str = r#"{
    "id": 1, "name": "1.0.0",
    "targets": [ { "name": "minecraft", "version": "1.20.1", "type": "game" }, { "name": "forge", "version": "47.2.0", "type": "modloader" } ],
    "files": [
        { "path": "./mods/", "name": "server-only.jar", "url": "https://files.feed-the-beast.com/blob/aa/aa.jar", "serveronly": true,
          "clientonly": false, "sha1": "aa", "size": 5 },
        { "path": "./mods/", "name": "AE2-Things-1.2.1.jar", "url": "https://edge.forgecdn.net/files/4616/683/AE2-Things-1.2.1.jar",
          "serveronly": false, "sha1": "9862284af52931df937980f199a401bfe6651587", "size": 70813,
          "curseforge": { "project": "609977", "file": "4616683" } },
        { "path": "./mods/", "name": "left-to-curseforge.jar", "url": "", "sha1": "", "size": 0,
          "curseforge": { "project": 238222, "file": "4712868" } },
        { "path": "./mods/", "name": "nowhere.jar", "url": "", "sha1": "", "size": 0 }
    ]
}"#;

#[test]
fn a_file_only_a_server_runs_is_left_out_of_the_instance() {
    let modpack = modpack_from("Pack".to_string(), &content_version(), version_of(FILES)).expect("the version maps");
    assert!(modpack.files.iter().all(|file| file.path != "mods/server-only.jar"));
}

#[test]
fn a_file_ftb_gives_no_address_for_keeps_its_curseforge_ids() {
    let modpack = modpack_from("Pack".to_string(), &content_version(), version_of(FILES)).expect("the version maps");
    let paths: Vec<&str> = modpack.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        ["mods/AE2-Things-1.2.1.jar", "mods/left-to-curseforge.jar"],
        "a file with no address and no ids is left out"
    );
    let hosted = &modpack.files[0];
    assert_eq!(hosted.url, "https://edge.forgecdn.net/files/4616/683/AE2-Things-1.2.1.jar");
    assert_eq!(
        (hosted.project_id.as_deref(), hosted.file_id.as_deref()),
        (None, None),
        "a file with an address needs no lookup"
    );
    let left = &modpack.files[1];
    assert!(left.url.is_empty());
    assert_eq!((left.project_id.as_deref(), left.file_id.as_deref()), (Some("238222"), Some("4712868")));
    assert_eq!(
        (left.sha1.as_deref(), left.size),
        (None, None),
        "an empty hash and a zero size are not checked"
    );
}

#[test]
fn a_creator_is_found_by_the_packs_that_credit_them() {
    let pack = |id: i64, author: &str| -> SearchResult {
        let json = serde_json::json!({ "id": id, "name": format!("Pack {id}"), "authors": [{ "id": 3, "name": author, "type": "team" }] });
        serde_json::from_value::<FtbPack>(json).expect("the pack reads").into_search_result()
    };
    let profile = profile_of("ftb team", vec![pack(1, "FTB Team"), pack(2, "Someone"), pack(3, "FTB Team")]).expect("credited");
    assert_eq!(profile.name, "FTB Team");
    assert_eq!(profile.projects.iter().map(|pack| pack.id.as_str()).collect::<Vec<_>>(), ["1", "3"]);
    assert!(profile_of("Nobody", vec![pack(1, "FTB Team")]).is_none());
}
