use super::*;
use crate::support::{put, scratch};

#[test]
fn an_entry_is_reused_only_while_size_and_time_match() {
    let mut cache = HashCache::new();
    cache.insert("mods/a.jar".into(), 10, 1000, "ab".into());
    assert_eq!(cache.lookup("mods/a.jar", 10, 1000), Some("ab"));
    assert_eq!(cache.lookup("mods/a.jar", 11, 1000), None);
    assert_eq!(cache.lookup("mods/a.jar", 10, 1001), None);
    assert_eq!(cache.lookup("mods/b.jar", 10, 1000), None);
}

#[test]
fn save_and_load_round_trip() {
    let root = scratch("cache-round-trip");
    let mut cache = HashCache::new();
    cache.insert("mods/a.jar".into(), 10, 1000, "ab".into());
    cache.insert("config/x.toml".into(), 0, -5, "cd".into());
    cache.save(&root).expect("saves");

    let file = HashCache::file_path(&root);
    assert!(file.ends_with(".lodestone/sync-hashes.json"));
    assert!(file.is_file());
    assert!(!file.with_extension("json.tmp").exists());
    assert_eq!(HashCache::load(&root), cache);

    // Saving again replaces the file.
    cache.insert("mods/b.jar".into(), 1, 2, "ef".into());
    cache.save(&root).expect("saves over the old file");
    assert_eq!(HashCache::load(&root), cache);
}

#[test]
fn a_missing_or_broken_file_loads_empty() {
    let root = scratch("cache-broken");
    assert!(HashCache::load(&root).is_empty());
    put(&root, ".lodestone/sync-hashes.json", b"{not json");
    assert!(HashCache::load(&root).is_empty());
    put(&root, ".lodestone/sync-hashes.json", br#"{"version":99,"files":{}}"#);
    assert!(HashCache::load(&root).is_empty());
}
