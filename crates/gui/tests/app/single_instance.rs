use std::path::Path;

use super::*;

#[test]
fn the_pipe_is_in_the_windows_pipe_namespace() {
    let name = pipe_name(Path::new(r"C:\Users\a\AppData\Roaming\lodestone"));
    assert!(name.starts_with(r"\\.\pipe\lodestone-launcher-"), "{name}");
    assert_eq!(name.len(), r"\\.\pipe\lodestone-launcher-".len() + 16);
}

#[test]
fn each_config_folder_has_its_own_stable_pipe() {
    let installed = pipe_name(Path::new(r"C:\Users\a\AppData\Roaming\lodestone"));
    assert_eq!(installed, pipe_name(Path::new(r"C:\Users\a\AppData\Roaming\lodestone")));
    assert_ne!(installed, pipe_name(Path::new(r"D:\work\target\dev-env\config")));
    // FNV-1a's published value for "a", so the name is the same in every build.
    assert_eq!(stable_hash(b"a"), 0xaf63_dc4c_8601_ec8c);
}
