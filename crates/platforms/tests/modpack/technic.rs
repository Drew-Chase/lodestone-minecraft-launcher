use super::*;
use std::io::Write;
use zip::write::SimpleFileOptions;

/// The `version.json` a Forge 1.12.2 pack ships in `bin/`.
const FORGE: &str = r#"{
    "id": "1.12.2-forge1.12.2-14.23.5.2847",
    "inheritsFrom": "1.12.2",
    "libraries": [
        { "name": "org.ow2.asm:asm-all:5.2" },
        { "name": "net.minecraftforge:forge:1.12.2-14.23.5.2847" }
    ]
}"#;

/// The `version.json` of a Fabric pack.
const FABRIC: &str = r#"{
    "id": "fabric-loader-0.14.21-1.20.1",
    "libraries": [
        { "name": "net.fabricmc:fabric-loader:0.14.21" }
    ]
}"#;

/// The bytes of a zip holding the given entries, as a pack ships them.
fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer.start_file(*name, SimpleFileOptions::default()).expect("entry starts");
        writer.write_all(bytes).expect("entry writes");
    }
    writer.finish().expect("zip finishes").into_inner()
}

fn read(bytes: Vec<u8>) -> Result<Modpack, PlatformError> {
    read_pack(Cursor::new(bytes), Path::new("Hexxit.zip"))
}

#[test]
fn a_zip_names_its_loader_from_its_version_json() {
    let modpack = read(zip_of(&[("bin/version.json", FORGE.as_bytes()), ("mods/a.jar", "jar".as_bytes())])).expect("pack reads");
    assert_eq!(modpack.name, "Hexxit");
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.12.2-14.23.5.2847"));
    assert_eq!(modpack.minecraft, "1.12.2");
    assert_eq!(modpack.overrides.as_deref(), Some(""), "the zip unpacks from the instance root");
    assert_eq!(modpack.overrides_skip, ["bin/modpack.jar", "bin/version.json"]);
    assert!(modpack.files.is_empty(), "the zip itself carries the mods");
}

#[test]
fn the_descriptor_inside_modpack_jar_is_found() {
    let jar = zip_of(&[("version.json", FORGE.as_bytes())]);
    let modpack = read(zip_of(&[("bin/modpack.jar", jar.as_slice())])).expect("pack reads");
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.12.2-14.23.5.2847"));
}

#[test]
fn a_fabric_pack_names_fabric() {
    let modpack = read(zip_of(&[("bin/version.json", FABRIC.as_bytes())])).expect("pack reads");
    assert_eq!(modpack.loader, Some("fabric"));
    assert_eq!(modpack.loader_version.as_deref(), Some("0.14.21"));
    assert!(modpack.minecraft.is_empty(), "this Fabric descriptor names no Minecraft version");
}

fn described(json: &str) -> Described {
    describe(json.as_bytes(), Path::new("Pack.zip")).expect("the descriptor reads")
}

fn forge(version: &str, minecraft: &str) -> Described {
    Described {
        loader: Some("forge"),
        loader_version: Some(version.to_string()),
        minecraft: Some(minecraft.to_string()),
    }
}

#[test]
fn a_forge_library_with_a_classifier_names_the_build_alone() {
    let json = r#"{ "id": "1.21.1-forge-52.1.0", "inheritsFrom": "1.21.1",
        "libraries": [{ "name": "net.minecraftforge:forge:1.21.1-52.1.0:universal" }] }"#;
    assert_eq!(described(json), forge("1.21.1-52.1.0", "1.21.1"));
    let typed = r#"{ "id": "x", "libraries": [{ "name": "net.minecraftforge:fmlloader:1.20.1-47.2.0@jar" }] }"#;
    assert_eq!(described(typed), forge("1.20.1-47.2.0", "1.20.1"));
}

#[test]
fn forge_for_1_7_10_keeps_the_name_its_build_is_listed_under() {
    // The descriptor of The 1.7.10 Pack.
    let json = r#"{ "id": "1.7.10-Forge10.13.4.1614-1.7.10", "inheritsFrom": "1.7.10", "jar": "1.7.10",
        "libraries": [{ "name": "net.minecraftforge:forge:1.7.10-10.13.4.1614-1.7.10" }, { "name": "net.minecraft:launchwrapper:1.12" }] }"#;
    assert_eq!(described(json), forge("1.7.10-10.13.4.1614-1.7.10", "1.7.10"));
}

#[test]
fn forge_for_1_6_4_takes_its_minecraft_version_from_the_profiles_id() {
    // The descriptor in Tekkit's basemods: the library names the build alone, and nothing is inherited.
    let json = r#"{ "id": "1.6.4-Forge9.11.1.965",
        "libraries": [{ "name": "net.minecraftforge:minecraftforge:9.11.1.965" }, { "name": "net.minecraft:launchwrapper:1.8" }] }"#;
    assert_eq!(described(json), forge("1.6.4-9.11.1.965", "1.6.4"));
}

#[test]
fn a_forge_build_with_no_minecraft_version_anywhere_stands_alone() {
    let json = r#"{ "id": "custom", "libraries": [{ "name": "net.minecraftforge:minecraftforge:9.11.1.965" }] }"#;
    assert_eq!(
        described(json),
        Described {
            loader: Some("forge"),
            loader_version: Some("9.11.1.965".to_string()),
            minecraft: None,
        }
    );
}

#[test]
fn neoforge_is_named_by_its_id_or_its_arguments() {
    let neoforge = |version: &str| Described {
        loader: Some("neoforge"),
        loader_version: Some(version.to_string()),
        minecraft: Some("1.21.1".to_string()),
    };
    let by_id = r#"{ "id": "neoforge-21.1.95", "inheritsFrom": "1.21.1",
        "libraries": [{ "name": "net.neoforged.fancymodloader:loader:4.0.38" }] }"#;
    assert_eq!(described(by_id), neoforge("21.1.95"));
    let by_arguments = r#"{ "id": "custom", "libraries": [],
        "arguments": { "game": ["--fml.neoForgeVersion", "21.1.95", "--fml.mcVersion", "1.21.1", { "rules": [] }] } }"#;
    assert_eq!(described(by_arguments), neoforge("21.1.95"));
    assert_eq!(neoforge_in("1.20.1-neoforge-47.1.106").as_deref(), Some("47.1.106"));
    assert_eq!(neoforge_in("1.20.1-forge-47.2.0"), None);
}

#[test]
fn fabric_and_vanilla_take_the_minecraft_version_they_inherit() {
    let fabric = r#"{ "id": "fabric-loader-0.16.7-1.21.1", "inheritsFrom": "1.21.1",
        "libraries": [{ "name": "net.fabricmc:fabric-loader:0.16.7" }] }"#;
    assert_eq!(
        described(fabric),
        Described {
            loader: Some("fabric"),
            loader_version: Some("0.16.7".to_string()),
            minecraft: Some("1.21.1".to_string()),
        }
    );
    assert_eq!(described(r#"{ "id": "1.12.2" }"#), Described::default());
}

/// The two property files in Hexxit's `bin/modpack.jar`, which holds no `version.json`.
const FORGE_PROPERTIES: &str = "forge.major.number=7\nforge.minor.number=8\nforge.revision.number=1\nforge.build.number=737\n";
const FML_PROPERTIES: &str = "#Sat, 15 Jun 2013 01:24:58 -0600\nfmlbuild.major.number=5\nfmlbuild.mcversion=1.5.2\nfmlbuild.branch=master\n";

#[test]
fn a_forge_jar_from_before_profiles_names_its_build_in_its_properties() {
    let jar = zip_of(&[
        ("forgeversion.properties", FORGE_PROPERTIES.as_bytes()),
        ("fmlversion.properties", FML_PROPERTIES.as_bytes()),
    ]);
    let modpack = read(zip_of(&[("bin/modpack.jar", jar.as_slice())])).expect("pack reads");
    assert_eq!(modpack.loader, Some("forge"));
    assert_eq!(modpack.loader_version.as_deref(), Some("1.5.2-7.8.1.737"));
    assert_eq!(modpack.minecraft, "1.5.2");
}

#[test]
fn forge_properties_without_a_minecraft_version_name_the_build_alone() {
    let described = describe_properties(FORGE_PROPERTIES.as_bytes(), None);
    assert_eq!(described.loader_version.as_deref(), Some("7.8.1.737"));
    assert_eq!(described.minecraft, None);
    assert_eq!(
        describe_properties(b"forge.major.number=7\n", None),
        Described::default(),
        "half a version names nothing"
    );
}

#[test]
fn a_loader_jar_that_says_nothing_about_itself_is_vanilla() {
    let jar = zip_of(&[("net/minecraft/client/Minecraft.class", "class".as_bytes())]);
    let found = describe_zip(Cursor::new(zip_of(&[("bin/modpack.jar", jar.as_slice())])), Path::new("Pack.zip")).expect("zip reads");
    assert_eq!(found, Some(Described::default()), "the descriptor was found, and it names no loader");
    let none = describe_zip(Cursor::new(zip_of(&[("mods/a.jar", "jar".as_bytes())])), Path::new("Pack.zip")).expect("zip reads");
    assert_eq!(none, None, "a zip with no descriptor says so, and the next zip is asked");
}

#[test]
fn a_zip_without_a_descriptor_is_vanilla() {
    let modpack = read(zip_of(&[("mods/a.jar", "jar".as_bytes())])).expect("pack reads");
    assert_eq!(modpack.loader, None);
    assert_eq!(modpack.loader_version, None);
}

#[test]
fn a_file_that_is_not_a_zip_is_a_parse_error() {
    let error = read(b"not a zip".to_vec()).expect_err("not a zip");
    assert!(matches!(error, PlatformError::ModpackParse { .. }));
}

#[test]
fn a_descriptor_that_is_not_json_is_a_parse_error() {
    let error = read(zip_of(&[("bin/version.json", "{".as_bytes())])).expect_err("bad descriptor");
    assert!(matches!(error, PlatformError::ModpackParse { .. }));
}

#[test]
fn an_entry_past_its_limit_is_refused_not_read() {
    let big = vec![b' '; 2048];
    let mut zip = zip::ZipArchive::new(Cursor::new(zip_of(&[("bin/version.json", &big)]))).expect("zip opens");
    let error = read_entry(&mut zip, Path::new("Hexxit.zip"), "bin/version.json", 1024).expect_err("too large");
    assert!(error.to_string().contains("larger than 1024 bytes"), "{error}");
    let fits = read_entry(&mut zip, Path::new("Hexxit.zip"), "bin/version.json", 2048).expect("fits");
    assert_eq!(fits.map(|bytes| bytes.len()), Some(2048));
}
