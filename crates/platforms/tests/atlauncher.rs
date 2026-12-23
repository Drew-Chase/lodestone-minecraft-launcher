use super::*;

/// Recorded slice of the real `/v1/pack/SkyFactory` response.
const PACK: &str = r#"{
    "error": false,
    "code": 200,
    "message": null,
    "data": {
        "id": 190,
        "name": "Sky Factory",
        "safeName": "SkyFactory",
        "type": "public",
        "description": "A skyblock pack",
        "versions": [
            { "version": "2.4.1", "minecraft": "1.7.10", "published": 1639190283 },
            { "version": "2.4", "minecraft": "1.7.10", "published": 1639190283 }
        ]
    }
}"#;

/// A slice of a recorded modern pack's `Configs.json`, with one mod of each kind the install treats
/// differently: a server mod, an optional mod nobody selected, a server-only mod, and an archive.
const CONFIGS: &str = r#"{
    "version": "v5.11.0",
    "minecraft": "1.20.1",
    "loader": {
        "type": "fabric",
        "choose": false,
        "metadata": { "minecraft": "1.20.1", "loader": "0.16.7", "yarn": "1.20.1+build.10" },
        "className": "com.atlauncher.data.loaders.fabric.FabricLoader"
    },
    "mods": [
        { "name": "Ad Astra", "version": "1.15.18", "url": "packs/AllTheFabric5/files/ad_astra.jar", "file": "ad_astra.jar",
          "download": "server", "md5": "6351032dcd329824553a1ca29b44094f", "filesize": 7270527, "type": "mods",
          "client": true, "optional": false, "selected": false },
        { "name": "Extras", "version": "1", "url": "packs/AllTheFabric5/files/extras.jar", "file": "extras.jar",
          "download": "server", "filesize": 10, "type": "mods", "client": true, "optional": true, "selected": false },
        { "name": "Server Only", "version": "1", "url": "packs/AllTheFabric5/files/server.jar", "file": "server.jar",
          "download": "server", "filesize": 10, "type": "mods", "client": false, "optional": false, "selected": false },
        { "name": "Resources", "version": "1", "url": "packs/AllTheFabric5/files/resources.zip", "file": "resources.zip",
          "download": "server", "filesize": 20, "type": "extract", "extractTo": "mods", "extractFolder": "/mods/",
          "client": true, "optional": false, "selected": false }
    ],
    "configs": { "filesize": 5028823, "sha1": "768aedf6972e5f7d2e6fc50f181b5b142240637d" },
    "noConfigs": false,
    "java": { "min": 17, "max": 17 },
    "memory": 2048
}"#;

fn version() -> ContentVersion {
    ContentVersion {
        id: "v5.11.0".to_string(),
        project_id: Some("AllTheFabric5".to_string()),
        name: Some("v5.11.0".to_string()),
        version_number: "v5.11.0".to_string(),
        content_type: ContentType::Modpack,
        minecraft_versions: vec!["1.20.1".to_string()],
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

fn configs(json: &str) -> PackConfigs {
    serde_json::from_str(json).expect("recorded configs parse")
}

#[test]
fn the_pack_envelope_parses() {
    let envelope: Envelope<Pack> = serde_json::from_str(PACK).expect("recorded payload parses");
    let pack = envelope.data.expect("data present");
    assert_eq!(pack.name, "Sky Factory");
    assert_eq!(pack.safe_name.as_deref(), Some("SkyFactory"));
    assert_eq!(pack.versions.len(), 2);
    assert_eq!(pack.versions[0].version, "2.4.1");
    assert_eq!(pack.versions[0].minecraft_version, "1.7.10");
}

#[test]
fn versions_map_with_their_minecraft_version() {
    let envelope: Envelope<Pack> = serde_json::from_str(PACK).expect("recorded payload parses");
    let pack = envelope.data.expect("data present");
    let versions: Vec<ContentVersion> = pack
        .versions
        .into_iter()
        .map(|version| ContentVersion {
            id: version.version.clone(),
            project_id: None,
            name: Some(version.version.clone()),
            version_number: version.version,
            content_type: ContentType::Modpack,
            minecraft_versions: vec![version.minecraft_version],
            loaders: Vec::new(),
            downloads: 0,
            date: version.published.map(|published| published.to_string()),
            changelog_url: None,
            files: Vec::new(),
            changelog: None,
            channel: None,
            dependencies: Vec::new(),
        })
        .collect();
    assert_eq!(versions.len(), 2);
    assert_eq!(versions[0].minecraft_versions, ["1.7.10"]);
}

#[test]
fn a_modern_pack_maps_onto_a_fabric_modpack() {
    let modpack = modpack_from("All the Fabric 5".to_string(), "AllTheFabric5", &version(), configs(CONFIGS)).expect("pack maps");
    assert_eq!(modpack.minecraft, "1.20.1");
    assert_eq!(modpack.loader, Some("fabric"));
    assert_eq!(modpack.loader_version.as_deref(), Some("0.16.7"));
    assert_eq!(modpack.files.len(), 1, "the optional and server-only mods are left out");
    assert_eq!(modpack.files[0].path, "mods/ad_astra.jar");
    assert_eq!(
        modpack.files[0].url,
        "https://download.nodecdn.net/containers/atl/packs/AllTheFabric5/files/ad_astra.jar"
    );
    assert_eq!(modpack.files[0].size, Some(7270527));
}

#[test]
fn archives_unpack_into_their_folders_and_the_configs_are_fetched() {
    let modpack = modpack_from("All the Fabric 5".to_string(), "AllTheFabric5", &version(), configs(CONFIGS)).expect("pack maps");
    assert_eq!(modpack.archives.len(), 2);
    let resources = &modpack.archives[0];
    assert_eq!(resources.name, "resources.zip");
    assert_eq!(resources.target, "mods");
    assert_eq!(resources.prefix, "mods");
    let configs_zip = &modpack.archives[1];
    assert_eq!(configs_zip.name, "Configs.zip");
    assert_eq!(
        configs_zip.url,
        "https://download.nodecdn.net/containers/atl/packs/AllTheFabric5/versions/v5.11.0/Configs.zip"
    );
    assert_eq!(configs_zip.sha1.as_deref(), Some("768aedf6972e5f7d2e6fc50f181b5b142240637d"));
    assert_eq!(configs_zip.target, "");
}

/// The loader block of the real Resonant Rise 5.0.0-pre.3 pack: a Forge pack keeps its build under `version` and
/// `rawVersion`, and has no `loader` field.
const FORGE_LOADER: &str = r#""loader": {
        "type": "forge",
        "choose": false,
        "metadata": { "minecraft": "1.12.2", "version": "14.23.5.2847", "rawVersion": "1.12.2-14.23.5.2847",
                      "installerSha1": "b3e0d2a2d00ef8a45bd06fa1ab7bb833c15c78be", "installerSize": 5336478 },
        "className": "com.atlauncher.data.loaders.forge.ForgeLoader"
    }"#;

/// The loader block of the real Pixelmon 1.21.1 pack: NeoForge keeps its build the same way, beside an empty `loader`.
const NEOFORGE_LOADER: &str = r#""loader": {
        "type": "neoforge",
        "choose": false,
        "metadata": { "minecraft": "1.21.1", "version": "21.1.248", "rawVersion": "21.1.248", "loader": "" },
        "className": "com.atlauncher.data.loaders.neoforge.NeoForgeLoader"
    }"#;

/// A pack's `Configs.json` for Minecraft `minecraft`, with the loader block and the mods given. `loader` is empty for a
/// pack that has no loader block.
fn pack_json(minecraft: &str, loader: &str, mods: &str) -> String {
    let loader = if loader.is_empty() { String::new() } else { format!("{loader},") };
    format!(r#"{{ "version": "1", "minecraft": "{minecraft}", {loader} "mods": [{mods}], "noConfigs": true }}"#)
}

/// One mod entry with the fields every real entry carries, and the `extra` fields on top.
fn entry(name: &str, kind: &str, download: &str, file: &str, extra: &str) -> String {
    let extra = if extra.is_empty() { String::new() } else { format!(", {extra}") };
    format!(
        r#"{{ "name": "{name}", "type": "{kind}", "download": "{download}", "file": "{file}", "url": "packs/Pack/files/{file}",
              "client": true, "optional": false, "selected": false, "filesize": 10, "website": "https://example.com/{name}"{extra} }}"#
    )
}

fn read(json: &str) -> Modpack {
    modpack_from("Pack".to_string(), "Pack", &version(), configs(json)).expect("the pack maps")
}

#[test]
fn a_forge_pack_reads_its_build_from_the_loader_block_as_real_packs_write_it() {
    let modpack = read(&pack_json("1.12.2", FORGE_LOADER, ""));
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.12.2-14.23.5.2847"));
}

#[test]
fn a_forge_build_named_alone_takes_the_minecraft_version_in_front() {
    let block = FORGE_LOADER.replace(r#""rawVersion": "1.12.2-14.23.5.2847","#, "");
    let modpack = read(&pack_json("1.12.2", &block, ""));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.12.2-14.23.5.2847"));
}

#[test]
fn a_neoforge_pack_reads_its_build_and_ignores_the_empty_loader_field() {
    let modpack = read(&pack_json("1.21.1", NEOFORGE_LOADER, ""));
    assert_eq!(modpack.loader, Some("neoforge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("21.1.248"));
}

#[test]
fn a_forge_block_that_asks_for_the_recommended_build_passes_the_word_on() {
    let block = r#""loader": { "type": "forge", "metadata": { "minecraft": "1.12.2", "recommended": true } }"#;
    let modpack = read(&pack_json("1.12.2", block, ""));
    assert_eq!(modpack.loader_version.as_deref(), Some("recommended"), "the install looks the build up");
    let block = r#""loader": { "type": "forge", "metadata": { "minecraft": "1.12.2", "latest": true } }"#;
    assert_eq!(read(&pack_json("1.12.2", block, "")).loader_version.as_deref(), Some("latest"));
}

#[test]
fn a_pack_with_no_loader_block_takes_forge_from_its_forge_mod() {
    // The Forge entry of the real SkyFactory 2.4.1 pack.
    let forge = entry(
        "Minecraft Forge",
        "forge",
        "server",
        "forge-1.7.10-10.13.3.1395-1710ls-universal.jar",
        r#""version": "10.13.3.1395""#,
    );
    let mods = format!("{forge}, {}", entry("Chisel", "mods", "server", "chisel.jar", ""));
    let modpack = read(&pack_json("1.7.10", "", &mods));
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.7.10-10.13.3.1395"));
    assert_eq!(modpack.files.len(), 1, "Forge itself is installed, not placed");
    assert_eq!(modpack.files[0].path, "mods/chisel.jar");
    assert!(modpack.skipped.is_empty());
}

#[test]
fn a_forge_mod_with_no_version_is_read_from_the_name_of_its_jar() {
    let forge = entry("Forge", "forge", "server", "forge-1.6.4-9.11.1.953-universal.jar", "");
    let modpack = read(&pack_json("1.6.4", "", &forge));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.6.4-9.11.1.953"));
}

#[test]
fn the_forge_jar_of_a_pack_with_a_loader_block_is_left_out_without_a_word() {
    let forge = entry(
        "Forge",
        "forge",
        "server",
        "forge-1.12.2-14.23.5.2800-universal.jar",
        r#""version": "14.23.5.2800""#,
    );
    let modpack = read(&pack_json("1.12.2", FORGE_LOADER, &forge));
    assert_eq!(
        modpack.loader_version.as_deref(),
        Some("1.12.2-14.23.5.2847"),
        "the loader block decides the build"
    );
    assert!(modpack.files.is_empty() && modpack.skipped.is_empty());
}

#[test]
fn an_old_pack_that_ships_forge_as_a_jar_mod_still_names_forge_as_its_loader() {
    let mods = entry(
        "Forge",
        "jar",
        "server",
        "minecraftforge-universal-1.4.7-6.6.2.534.zip",
        r#""version": "6.6.2.534""#,
    );
    let modpack = read(&pack_json("1.4.7", "", &mods));
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.4.7-6.6.2.534"));
    assert!(modpack.skipped.is_empty());
}

#[test]
fn each_type_of_mod_goes_to_the_folder_atlauncher_installs_it_in() {
    let mods = [
        entry("A", "mods", "server", "a.jar", ""),
        entry("B", "dependency", "server", "b.jar", ""),
        entry("C", "coremods", "server", "c.jar", ""),
        entry("D", "ic2lib", "server", "d.jar", ""),
        entry("E", "denlib", "server", "e.jar", ""),
        entry("F", "flan", "server", "f.zip", ""),
        entry("G", "plugins", "server", "g.jar", ""),
        entry("H", "resourcepack", "server", "h.zip", ""),
        entry("I", "texturepack", "server", "i.zip", ""),
        entry("J", "shaderpack", "server", "j.zip", ""),
        entry("K", "mcpc", "server", "k.jar", ""),
    ]
    .join(", ");
    let modpack = read(&pack_json("1.7.10", "", &mods));
    let paths: Vec<&str> = modpack.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "mods/a.jar",
            "mods/b.jar",
            "coremods/c.jar",
            "mods/ic2/d.jar",
            "mods/denlib/e.jar",
            "Flan/f.zip",
            "plugins/g.jar",
            "resourcepacks/h.zip",
            "texturepacks/i.zip",
            "shaderpacks/j.zip",
        ]
    );
    assert!(modpack.skipped.is_empty(), "a server jar is left out without a word");
}

#[test]
fn archives_of_each_type_unpack_where_atlauncher_unpacks_them() {
    let mods = [
        entry(
            "Servers",
            "extract",
            "server",
            "servers.zip",
            r#""extractTo": "root", "extractFolder": "servers/""#,
        ),
        entry("Millenaire", "millenaire", "server", "millenaire.zip", ""),
        entry("World", "worlds", "server", "world.zip", ""),
        entry(
            "Decomp",
            "decomp",
            "server",
            "decomp.zip",
            r#""decompType": "folder", "decompFile": "config/extra""#,
        ),
    ]
    .join(", ");
    let modpack = read(&pack_json("1.7.10", "", &mods));
    let unpacks: Vec<(&str, &str, &str)> = modpack
        .archives
        .iter()
        .map(|archive| (archive.name.as_str(), archive.target.as_str(), archive.prefix.as_str()))
        .collect();
    assert_eq!(
        unpacks,
        [
            ("servers.zip", "", "servers"),
            ("millenaire.zip", "mods", ""),
            ("world.zip", "saves", ""),
            ("decomp.zip", "config/extra", "config/extra"),
        ]
    );
}

#[test]
fn a_mod_only_a_browser_can_fetch_is_skipped_and_the_pack_still_installs() {
    let mods = format!(
        "{}, {}",
        entry("Kept", "mods", "server", "kept.jar", ""),
        entry(
            "Railcraft",
            "mods",
            "browser",
            "railcraft.jar",
            r#""curse_id": null, "curse_file_id": null"#
        )
    );
    let modpack = read(&pack_json("1.7.10", "", &mods));
    assert_eq!(modpack.files.len(), 1);
    assert_eq!(
        modpack.skipped,
        [SkippedFile {
            name: "Railcraft".to_string(),
            reason: SkipReason::ByHand,
            website: Some("https://example.com/Railcraft".to_string()),
        }]
    );
}

#[test]
fn a_browser_mod_the_pack_names_on_curseforge_is_left_for_curseforge_to_resolve() {
    let mods = entry(
        "JourneyMap",
        "mods",
        "browser",
        "journeymap.jar",
        r#""curse_id": 32274, "curse_file_id": "2269324""#,
    );
    let modpack = read(&pack_json("1.8.9", "", &mods));
    assert!(modpack.skipped.is_empty());
    let file = &modpack.files[0];
    assert_eq!(file.path, "mods/journeymap.jar");
    assert!(file.url.is_empty(), "the link is asked of CurseForge by the ids");
    assert_eq!((file.project_id.as_deref(), file.file_id.as_deref()), (Some("32274"), Some("2269324")));
}

#[test]
fn a_jar_mod_and_a_type_nobody_knows_are_skipped_with_their_reasons() {
    let mods = [
        entry("OptiFine", "jar", "server", "optifine.zip", ""),
        entry("Odd", "holograms", "server", "odd.bin", ""),
        entry(
            "File",
            "decomp",
            "server",
            "one.zip",
            r#""decompType": "file", "decompFile": "options.txt""#,
        ),
    ]
    .join(", ");
    let modpack = read(&pack_json("1.5.2", "", &mods));
    assert!(modpack.files.is_empty() && modpack.archives.is_empty());
    let reasons: Vec<(&str, SkipReason)> = modpack.skipped.iter().map(|skipped| (skipped.name.as_str(), skipped.reason)).collect();
    assert_eq!(
        reasons,
        [
            ("OptiFine", SkipReason::JarMod),
            ("Odd", SkipReason::UnknownKind),
            ("File", SkipReason::UnknownKind)
        ]
    );
}

#[test]
fn a_loader_the_launcher_cannot_install_stops_the_install() {
    let json = CONFIGS.replace("\"type\": \"fabric\"", "\"type\": \"bukkit\"");
    let error = modpack_from("Bukkit pack".to_string(), "BukkitPack", &version(), configs(&json)).expect_err("unknown loader");
    assert!(matches!(error, PlatformError::UnsupportedPlatform { .. }));
}

#[test]
fn a_pack_with_no_configs_skips_the_config_archive() {
    let json = CONFIGS.replace("\"noConfigs\": false", "\"noConfigs\": true");
    let modpack = modpack_from("Plain pack".to_string(), "PlainPack", &version(), configs(&json)).expect("pack maps");
    assert!(modpack.archives.iter().all(|archive| archive.name != "Configs.zip"));
}
