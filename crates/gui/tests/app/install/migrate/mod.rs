use lodestone_platforms::{ContentFile, ContentType, ContentVersion};

use super::plan::Release;
use super::*;
use crate::app::pages::discover::Source;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-migrate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("instance/mods")).expect("scratch");
    dir
}

fn workspace(dir: &Path) -> Workspace {
    let ws = Workspace::new(dir.join("work"), dir.join("instance"), dir.join("base"));
    ws.create().expect("workspace");
    std::fs::create_dir_all(ws.staging().join("mods")).expect("staging");
    ws
}

fn install(ws: &Workspace, name: &str, replaces: Option<&str>, disabled: bool) -> Install {
    std::fs::write(ws.staging().join("mods").join(name), format!("new {name}")).expect("staged");
    let file = ContentFile {
        name: name.to_string(),
        url: "https://cdn.example/x.jar".to_string(),
        sha1: Some("ab".to_string()),
        size: None,
        primary: true,
    };
    Install {
        release: Release {
            source: Source::Modrinth,
            project_id: "p".to_string(),
            name: name.to_string(),
            version: ContentVersion {
                id: "v".to_string(),
                project_id: Some("p".to_string()),
                name: None,
                version_number: "2".to_string(),
                content_type: ContentType::Mod,
                minecraft_versions: Vec::new(),
                loaders: Vec::new(),
                downloads: 0,
                date: None,
                changelog_url: None,
                files: vec![file.clone()],
                changelog: None,
                channel: None,
                dependencies: Vec::new(),
            },
            file,
        },
        replaces: replaces.map(str::to_string),
        disabled,
    }
}

/// Every file in the instance's `mods/`, with its text.
fn listing(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_dir(dir.join("instance/mods"))
        .expect("mods")
        .flatten()
        .map(|entry| {
            let text = std::fs::read_to_string(entry.path()).expect("text");
            (entry.file_name().to_string_lossy().into_owned(), text)
        })
        .collect()
}

fn put(dir: &Path, names: &[&str]) {
    for name in names {
        std::fs::write(dir.join("instance/mods").join(name), format!("old {name}")).expect("jar");
    }
}

fn pairs(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items.iter().map(|(name, text)| (name.to_string(), text.to_string())).collect()
}

/// Six jars: two replaced (one under its own name), one off and replaced, one switched off, one left alone, and a stale copy under the
/// name the switched-off one takes.
fn mixed(ws: &Workspace, dir: &Path) -> Changes {
    put(
        dir,
        &["a-1.jar", "same.jar", "off-1.jar.disabled", "gone.jar", "gone.jar.disabled", "kept.jar"],
    );
    Changes {
        install: vec![
            install(ws, "a-2.jar", Some("a-1.jar"), false),
            install(ws, "same.jar", Some("same.jar"), false),
            install(ws, "off-2.jar", Some("off-1.jar.disabled"), true),
            install(ws, "lib.jar", None, false),
        ],
        disable: vec!["gone.jar".to_string()],
    }
}

#[test]
fn applying_swaps_the_jars_and_switches_off_the_rest() {
    let dir = scratch("apply");
    let ws = workspace(&dir);
    let changes = mixed(&ws, &dir);
    let applied = apply(&changes, &ws, "t".to_string()).expect("applied");
    assert_eq!(
        listing(&dir),
        pairs(&[
            ("a-2.jar", "new a-2.jar"),
            ("gone.jar.disabled", "old gone.jar"),
            ("kept.jar", "old kept.jar"),
            ("lib.jar", "new lib.jar"),
            ("off-2.jar.disabled", "new off-2.jar"),
            ("same.jar", "new same.jar"),
        ])
    );
    assert_eq!(applied.mod_count, 6);

    let record = ModSource {
        instance: "i".to_string(),
        platform: "curseforge".to_string(),
        project_id: "9".to_string(),
        version_id: "1".to_string(),
        version_number: None,
        name: "Gone".to_string(),
        file_name: "gone.jar".to_string(),
        sha1: None,
    };
    let sources = applied.sources("i", &HashMap::from([("gone.jar".to_string(), record)]));
    let names: Vec<&str> = sources.iter().map(|source| source.file_name.as_str()).collect();
    assert_eq!(names, ["a-2.jar", "same.jar", "off-2.jar.disabled", "lib.jar", "gone.jar.disabled"]);
    assert_eq!(sources[4].name, "Gone");
}

#[test]
fn a_rollback_after_the_swap_puts_every_jar_back() {
    let dir = scratch("rollback");
    let ws = workspace(&dir);
    let changes = mixed(&ws, &dir);
    let before = listing(&dir);
    apply(&changes, &ws, "t".to_string()).expect("applied");
    assert_ne!(listing(&dir), before);
    ws.roll_back().expect("rolled back");
    assert_eq!(listing(&dir), before);
}

#[test]
fn a_swap_that_fails_part_way_is_undone() {
    let dir = scratch("partial");
    let ws = workspace(&dir);
    let changes = mixed(&ws, &dir);
    let before = listing(&dir);
    std::fs::remove_file(ws.staging().join("mods/off-2.jar")).expect("one staged jar goes missing");
    apply(&changes, &ws, "t".to_string()).expect_err("a jar cannot be written");
    ws.roll_back().expect("rolled back");
    assert_eq!(listing(&dir), before);
}

#[test]
fn a_mod_that_left_the_folder_stops_the_migration_before_anything_moves() {
    let dir = scratch("changed");
    let ws = workspace(&dir);
    let changes = mixed(&ws, &dir);
    std::fs::remove_file(dir.join("instance/mods/a-1.jar")).expect("removed by hand");
    let before = listing(&dir);
    apply(&changes, &ws, "t".to_string()).expect_err("the folder changed");
    assert_eq!(listing(&dir), before);
    assert!(ws.read_journal().expect("readable").is_none());
}
