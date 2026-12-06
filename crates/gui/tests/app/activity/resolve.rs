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
        vec![(0, "fabric-api-base.jar".to_owned())],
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
fn nested_jars_are_listed_from_both_loaders_folders() {
    let dir = std::env::temp_dir().join(format!("lodestone-nested-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("the folder is made");
    let path = dir.join("outer.jar");
    let file = std::fs::File::create(&path).expect("the jar is made");
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for name in ["META-INF/jars/a.jar", "META-INF/jarjar/b.jar", "META-INF/MANIFEST.MF", "c.jar"] {
        zip.start_file(name, options).expect("an entry starts");
    }
    zip.finish().expect("the jar is written");
    let mut names = nested_jars(&path);
    names.sort();
    assert_eq!(names, ["a.jar", "b.jar"]);
    assert!(nested_jars(&dir.join("missing.jar")).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
