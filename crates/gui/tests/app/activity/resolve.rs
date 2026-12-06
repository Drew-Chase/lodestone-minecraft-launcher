use super::*;

fn jar(file_name: &str, id: Option<&str>) -> ModJar {
    ModJar {
        file_name: file_name.to_owned(),
        id: id.map(str::to_owned),
    }
}

fn resolver() -> Resolver {
    Resolver::new(
        vec![
            jar("sodium-0.6.jar", Some("sodium")),
            jar("jei.jar.disabled", Some("jei")),
            jar("noid.jar", None),
        ],
        vec![Nested {
            outer: 0,
            file_name: "fabric-api-base.jar".to_owned(),
            id: Some("fabric-api-base".to_owned()),
        }],
    )
}

#[test]
fn file_names_come_out_of_every_loader_form() {
    assert_eq!(file_name_of("file:/g/i/mods/sodium.jar").as_deref(), Some("sodium.jar"));
    assert_eq!(file_name_of("union:/g/i/mods/jei.jar#123!/").as_deref(), Some("jei.jar"));
    assert_eq!(file_name_of("jar:file:/g/i/mods/a.jar!/").as_deref(), Some("a.jar"));
    assert_eq!(file_name_of("file:/C:/Users/p/i/mods/w.jar").as_deref(), Some("w.jar"));
    assert_eq!(file_name_of(r"file:C:\Users\p\mods\w.jar").as_deref(), Some("w.jar"));
    assert_eq!(file_name_of("file:/g/i/mods/exploded/").as_deref(), Some("exploded"));
    assert_eq!(file_name_of("file:/"), None);
}

#[test]
fn a_jar_resolves_to_its_declared_id() {
    let resolved = resolver().resolve("file:/i/mods/sodium-0.6.jar").expect("resolves");
    assert_eq!(
        resolved,
        Resolved {
            key: "sodium".into(),
            jar: "sodium-0.6.jar".into()
        }
    );
}

#[test]
fn a_switched_off_jar_still_resolves() {
    let resolved = resolver().resolve("union:/i/mods/jei.jar#3!/").expect("resolves");
    assert_eq!(resolved.key, "jei");
    assert_eq!(resolved.jar, "jei.jar.disabled");
}

#[test]
fn a_nested_jar_resolves_to_the_jar_that_ships_it() {
    let resolved = resolver().resolve("file:/i/.fabric/processedMods/fabric-api-base.jar").expect("resolves");
    assert_eq!(resolved.key, "sodium");
}

#[test]
fn a_mixin_handler_resolves_by_mod_id() {
    assert_eq!(resolver().resolve("mixin:jei").expect("resolves").key, "jei");
    let unknown = resolver().resolve("mixin:gone").expect("resolves");
    assert_eq!(
        unknown,
        Resolved {
            key: "gone".into(),
            jar: String::new()
        }
    );
}

#[test]
fn a_jar_with_no_id_and_an_unknown_jar_resolve_by_stem() {
    assert_eq!(resolver().resolve("file:/i/mods/noid.jar").expect("resolves").key, "noid");
    let removed = resolver().resolve("file:/i/mods/removed-1.2.jar").expect("resolves");
    assert_eq!(
        removed,
        Resolved {
            key: "removed-1.2".into(),
            jar: "removed-1.2.jar".into()
        }
    );
}

#[test]
fn keys_drop_the_extension_and_the_switch() {
    assert_eq!(key_of("a.jar.disabled", None), "a");
    assert_eq!(key_of("a.jar", Some("")), "a");
    assert_eq!(key_of("a.jar", Some("alpha")), "alpha");
}

#[test]
fn a_jar_fabric_extracted_resolves_by_its_nested_id() {
    // As a real Fabric 1.21.1 run named it: the nested module's id, its own version, and a hash.
    let resolved = resolver()
        .resolve("file:/i/.fabric/processedMods/fabric-api-base-0.4.42+6573ed8c19-ea647f32a6eba937.jar")
        .expect("resolves");
    assert_eq!(resolved.key, "sodium");
    assert_eq!(resolver().resolve("mixin:fabric-api-base").expect("resolves").key, "sodium");
}

#[test]
fn the_longest_matching_id_wins() {
    let resolver = Resolver::new(
        vec![jar("fabric-api.jar", Some("fabric-api")), jar("other.jar", Some("other"))],
        vec![Nested {
            outer: 1,
            file_name: "x.jar".to_owned(),
            id: Some("fabric-api-base".to_owned()),
        }],
    );
    assert_eq!(resolver.resolve("file:/p/fabric-api-base-1.0-abc.jar").expect("resolves").key, "other");
    assert_eq!(resolver.resolve("file:/p/fabric-api-2.0-abc.jar").expect("resolves").key, "fabric-api");
}

#[test]
fn only_sources_outside_the_folder_need_the_nested_listings() {
    let plain = Resolver::new(vec![jar("sodium.jar", Some("sodium"))], Vec::new());
    assert!(plain.knows_directly("file:/i/mods/sodium.jar"));
    assert!(plain.knows_directly("mixin:sodium"));
    assert!(!plain.knows_directly("mixin:fabric-api-base"));
    assert!(!plain.knows_directly("file:/i/.fabric/processedMods/a-1-b.jar"));
}

/// A jar holding `entries`, each a name and its text.
fn jar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        zip.start_file(*name, options).expect("an entry starts");
        std::io::Write::write_all(&mut zip, bytes).expect("an entry is written");
    }
    zip.finish().expect("the jar is written").into_inner()
}

#[test]
fn each_loader_declares_its_id_in_its_own_file() {
    assert_eq!(
        declared_id(&jar_bytes(&[("fabric.mod.json", br#"{"id":"fab"}"#)])).as_deref(),
        Some("fab")
    );
    assert_eq!(
        declared_id(&jar_bytes(&[("quilt.mod.json", br#"{"quilt_loader":{"id":"qu"}}"#)])).as_deref(),
        Some("qu")
    );
    let toml = b"modLoader=\"javafml\"\n[[mods]]\n  modId = \"forgemod\"\n";
    assert_eq!(declared_id(&jar_bytes(&[("META-INF/mods.toml", toml)])).as_deref(), Some("forgemod"));
    assert_eq!(declared_id(&jar_bytes(&[("a.class", b"")])), None);
}

#[test]
fn nested_jars_are_listed_from_both_loaders_folders_with_their_ids() {
    let dir = std::env::temp_dir().join(format!("lodestone-nested-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder is made");
    let path = dir.join("outer.jar");
    let inner = jar_bytes(&[("fabric.mod.json", br#"{"id":"inner"}"#)]);
    let outer = jar_bytes(&[
        ("META-INF/jars/a.jar", &inner),
        ("META-INF/jarjar/b.jar", b"not a jar"),
        ("META-INF/MANIFEST.MF", b""),
        ("c.jar", b""),
    ]);
    std::fs::write(&path, outer).expect("the jar is written");
    let mut nested = nested_mods(&path, 3);
    nested.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    assert_eq!(
        nested,
        [
            Nested {
                outer: 3,
                file_name: "a.jar".to_owned(),
                id: Some("inner".to_owned()),
            },
            Nested {
                outer: 3,
                file_name: "b.jar".to_owned(),
                id: None,
            },
        ]
    );
    assert!(nested_mods(&dir.join("missing.jar"), 0).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
