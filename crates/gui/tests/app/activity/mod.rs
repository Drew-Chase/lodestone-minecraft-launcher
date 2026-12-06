use std::path::{Path, PathBuf};

use super::*;

#[test]
fn the_settings_name_the_log_and_each_mod_folder_with_forward_slashes() {
    let text = properties(
        Path::new(r"C:\Users\p\lodestone\activity\a\1.jsonl"),
        &[PathBuf::from(r"C:\games\SMP\mods"), PathBuf::from("/g/SMP/.fabric/processedMods")],
    );
    assert_eq!(
        text,
        "output=C:/Users/p/lodestone/activity/a/1.jsonl\nflush=2000\nroot.0=C:/games/SMP/mods\nroot.1=/g/SMP/.fabric/processedMods\n"
    );
}

#[test]
fn the_settings_file_sits_beside_its_log() {
    assert_eq!(config_of(Path::new("/a/b/12.jsonl")), Path::new("/a/b/12.properties"));
}

#[test]
fn the_jar_name_follows_its_bytes() {
    assert_eq!(short_hash(b"abc"), "a9993e364706");
    assert_ne!(short_hash(b"abc"), short_hash(b"abd"));
}
