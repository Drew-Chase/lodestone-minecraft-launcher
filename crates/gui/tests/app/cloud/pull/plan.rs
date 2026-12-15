use super::*;

fn remote(path: &str, sha: char, size: u64) -> VersionFile {
    VersionFile {
        path: path.into(),
        sha256: sha.to_string().repeat(64),
        size,
        mtime_ms: 0,
        url: format!("https://store.test/{sha}"),
    }
}

fn local(path: &str, sha: char) -> FileEntry {
    FileEntry {
        path: path.into(),
        sha256: sha.to_string().repeat(64),
        size: 1,
        mtime_ms: 0,
    }
}

#[test]
fn only_paths_inside_a_synced_folder_are_safe() {
    for good in ["mods/a.jar", "config/x/y.toml", "shaderpacks/s.zip"] {
        assert!(safe_path(good), "{good}");
    }
    for bad in [
        "",
        "mods",
        "options.txt",
        "saves/w/level.dat",
        "../mods/a.jar",
        "mods/../../a",
        "/mods/a.jar",
        "mods\\a.jar",
        "mods/./a",
        "mods/C:/x",
        "mods//a",
    ] {
        assert!(!safe_path(bad), "{bad}");
    }
}

#[test]
fn a_pull_fetches_what_differs_and_keeps_what_matches() {
    let plan = plan(
        &[
            remote("mods/a.jar", 'a', 5),
            remote("mods/b.jar", 'b', 7),
            remote("config/c.toml", 'c', 2),
        ],
        &[local("mods/a.jar", 'a'), local("mods/b.jar", 'x')],
        &Placed::default(),
    )
    .unwrap();
    let fetched: Vec<&str> = plan.fetch.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(fetched, ["mods/b.jar", "config/c.toml"]);
    assert_eq!(plan.unchanged, 1);
    assert!(plan.remove.is_empty());
}

#[test]
fn only_files_the_mirror_placed_and_left_alone_are_removed() {
    let mut placed = Placed::default();
    placed.files.insert("mods/old.jar".into(), "o".repeat(64));
    placed.files.insert("mods/edited.jar".into(), "e".repeat(64));
    let plan = plan(
        &[remote("mods/a.jar", 'a', 5)],
        &[local("mods/old.jar", 'o'), local("mods/edited.jar", 'z'), local("mods/mine.jar", 'm')],
        &placed,
    )
    .unwrap();
    assert_eq!(plan.remove, ["mods/old.jar"]);
}

#[test]
fn a_version_with_an_unsafe_path_is_refused_whole() {
    let refused = plan(&[remote("mods/a.jar", 'a', 1), remote("../escape", 'b', 1)], &[], &Placed::default());
    assert_eq!(refused, Err(Refusal::Unsafe("../escape".into())));
}

#[test]
fn a_digest_at_two_paths_counts_its_bytes_once() {
    let plan = plan(
        &[
            remote("mods/a.jar", 'a', 5),
            remote("config/a.copy", 'a', 5),
            remote("mods/b.jar", 'b', 2),
        ],
        &[],
        &Placed::default(),
    )
    .unwrap();
    assert_eq!(plan.bytes(), 7);
}

#[test]
fn the_record_lists_every_path_of_the_version() {
    let record = Placed::of(9, &[remote("mods/a.jar", 'a', 5)]);
    assert_eq!(record.version_id, Some(9));
    assert_eq!(record.files.get("mods/a.jar").map(String::as_str), Some("a".repeat(64).as_str()));
    let text = serde_json::to_string(&record).unwrap();
    assert_eq!(serde_json::from_str::<Placed>(&text).unwrap(), record);
}
