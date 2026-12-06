use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::*;

/// A folder under the system temp directory that no other test shares.
fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-mangohud-{:016x}", fastrand::u64(..)));
    fs::create_dir_all(&dir).expect("the scratch folder can be created");
    dir
}

/// Creates `dir`, with a file called [`PROGRAM`] in it, and returns that file's path.
fn holding(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).expect("the folder can be created");
    let file = dir.join(PROGRAM);
    fs::write(&file, "").expect("the program can be written");
    file
}

#[test]
fn the_program_is_found_in_the_first_directory_on_path_that_holds_it() {
    let root = scratch_dir();
    let first = holding(&root.join("first"));
    let second = holding(&root.join("second"));
    let path = std::env::join_paths([first.parent().unwrap(), second.parent().unwrap()]).expect("the folders can be joined");

    assert_eq!(find_on_path(Some(&path), PROGRAM), Some(first));
    fs::remove_dir_all(&root).ok();
}

#[test]
fn a_directory_without_the_program_is_passed_over() {
    let root = scratch_dir();
    fs::create_dir_all(root.join("empty")).expect("the folder can be created");
    let holds = holding(&root.join("holds"));
    let path = std::env::join_paths([root.join("empty"), holds.parent().unwrap().to_path_buf()]).expect("the folders can be joined");

    assert_eq!(find_on_path(Some(&path), PROGRAM), Some(holds));
    fs::remove_dir_all(&root).ok();
}

#[test]
fn a_program_in_no_directory_on_path_is_not_found() {
    let root = scratch_dir();
    let path = std::env::join_paths([&root]).expect("the folder can be joined");

    assert_eq!(find_on_path(Some(&path), PROGRAM), None);
    assert_eq!(find_on_path(None, PROGRAM), None, "an unset PATH finds nothing");
    fs::remove_dir_all(&root).ok();
}

#[test]
fn a_relative_directory_on_path_is_not_searched() {
    // Created in the working directory, which a relative entry of PATH would name. Removed before the check.
    let name = format!("lodestone-mangohud-relative-{:016x}", fastrand::u64(..));
    holding(Path::new(&name));
    let found = find_on_path(Some(OsStr::new(&name)), PROGRAM);
    fs::remove_dir_all(&name).ok();

    assert_eq!(found, None, "a relative folder is not a place to start a game from");
}

#[test]
fn the_overlay_wraps_a_game_only_when_it_is_asked_for() {
    assert_eq!(wrapper_for(false), None, "a launch without the setting never runs through MangoHud");
    assert_eq!(
        wrapper_for(true),
        program(),
        "a launch that asks for it runs through MangoHud where it is installed"
    );
}
