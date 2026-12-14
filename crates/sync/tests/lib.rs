use std::fs;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime};

use super::*;
use crate::support::{put, scratch};

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn run(root: &Path, cache: &mut HashCache) -> Built {
    build(root, cache, &AtomicBool::new(false), |_| {}).expect("builds")
}

#[test]
fn builds_a_sorted_manifest_with_forward_slashes() {
    let root = scratch("build-manifest");
    put(&root, "mods/b.jar", b"abc");
    put(&root, "config/deep/a.toml", b"abc");
    put(&root, "saves/w/level.dat", b"abc");
    let built = run(&root, &mut HashCache::new());
    let paths: Vec<&str> = built.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["config/deep/a.toml", "mods/b.jar"]);
    assert!(
        built
            .files
            .iter()
            .all(|file| file.sha256 == ABC && file.size == 3 && !file.path.contains('\\'))
    );
    assert_eq!(built.hashed, 2);
}

#[test]
fn a_file_entry_serialises_to_the_server_fields() {
    let entry = FileEntry {
        path: "mods/a.jar".into(),
        sha256: ABC.into(),
        size: 3,
        mtime_ms: 42,
    };
    assert_eq!(
        serde_json::to_value(&entry).expect("serialises"),
        serde_json::json!({"path": "mods/a.jar", "sha256": ABC, "size": 3, "mtime_ms": 42})
    );
}

#[test]
fn cache_hits_skip_hashing() {
    let root = scratch("build-cache-hits");
    put(&root, "mods/a.jar", b"abc");
    put(&root, "config/b.txt", b"other");
    let mut cache = HashCache::new();
    let first = run(&root, &mut cache);
    assert_eq!(first.hashed, 2);
    assert_eq!(cache.len(), 2);
    let second = run(&root, &mut cache);
    assert_eq!(second.hashed, 0);
    assert_eq!(second.files, first.files);
}

#[test]
fn a_changed_time_hashes_again() {
    let root = scratch("build-mtime");
    let file = put(&root, "mods/a.jar", b"abc");
    let mut cache = HashCache::new();
    run(&root, &mut cache);
    fs::write(&file, b"xyz").expect("rewrites");
    let later = SystemTime::now() + Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(&file)
        .expect("opens")
        .set_modified(later)
        .expect("sets the time");
    let built = run(&root, &mut cache);
    assert_eq!(built.hashed, 1);
    assert_ne!(built.files[0].sha256, ABC);
    assert_eq!(cache.get("mods/a.jar").expect("kept").sha256, built.files[0].sha256);
}

#[test]
fn entries_for_removed_files_are_dropped() {
    let root = scratch("build-drop");
    put(&root, "mods/a.jar", b"abc");
    let gone = put(&root, "mods/b.jar", b"abc");
    let mut cache = HashCache::new();
    run(&root, &mut cache);
    fs::remove_file(gone).expect("removes");
    run(&root, &mut cache);
    assert_eq!(cache.len(), 1);
    assert!(cache.get("mods/b.jar").is_none());
}

#[test]
fn cancelling_stops_the_build() {
    let root = scratch("build-cancel");
    put(&root, "mods/a.jar", b"abc");
    put(&root, "mods/b.jar", b"abc");
    put(&root, "mods/c.jar", b"abc");
    assert!(matches!(
        build(&root, &mut HashCache::new(), &AtomicBool::new(true), |_| {}),
        Err(Error::Cancelled)
    ));

    // Cancelled after the first file: the build stops before the rest, and keeps what it hashed.
    let cancel = AtomicBool::new(false);
    let mut cache = HashCache::new();
    let result = build(&root, &mut cache, &cancel, |progress| {
        if progress.files_done == 1 {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(cache.len(), 1);
}

#[test]
fn progress_knows_the_totals_from_the_start() {
    let root = scratch("build-progress");
    put(&root, "mods/a.jar", b"abc");
    put(&root, "config/b.txt", b"hello");
    let mut reports = Vec::new();
    build(&root, &mut HashCache::new(), &AtomicBool::new(false), |progress| reports.push(progress)).expect("builds");
    assert_eq!(reports.len(), 3);
    assert!(reports.iter().all(|report| report.files_total == 2 && report.bytes_total == 8));
    assert_eq!((reports[0].files_done, reports[0].bytes_done), (0, 0));
    assert_eq!((reports[1].files_done, reports[1].bytes_done), (1, 5));
    assert_eq!((reports[2].files_done, reports[2].bytes_done), (2, 8));
}

#[test]
fn the_cache_survives_a_save_and_load_between_builds() {
    let root = scratch("build-persist");
    put(&root, "mods/a.jar", b"abc");
    let mut cache = HashCache::new();
    run(&root, &mut cache);
    cache.save(&root).expect("saves");
    let mut loaded = HashCache::load(&root);
    assert_eq!(loaded, cache);
    assert_eq!(run(&root, &mut loaded).hashed, 0);
}

#[test]
fn the_cache_file_itself_never_syncs() {
    let root = scratch("build-own-cache");
    put(&root, "mods/a.jar", b"abc");
    let mut cache = HashCache::new();
    run(&root, &mut cache);
    cache.save(&root).expect("saves");
    let built = run(&root, &mut cache);
    assert_eq!(built.files.len(), 1);
}
