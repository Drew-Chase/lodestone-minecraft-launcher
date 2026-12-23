use std::sync::atomic::AtomicBool;

use super::*;
use crate::support::{put, scratch};

fn paths(listing: &Listing) -> Vec<&str> {
    listing.files.iter().map(|listed| listed.path.as_str()).collect()
}

#[test]
fn only_the_synced_folders_are_walked() {
    let root = scratch("walk-roots");
    for path in [
        "mods/a.jar",
        "mods/b.jar.disabled",
        "shaderpacks/s.zip",
        "resourcepacks/r.zip",
        "datapacks/d.zip",
        "config/sub/deep/x.toml",
        "saves/world/level.dat",
        "logs/latest.log",
        ".lodestone/sync-hashes.json",
        "options.txt",
        "screenshots/a.png",
        "nested/mods/c.jar",
    ] {
        put(&root, path, b"x");
    }
    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert_eq!(
        paths(&listing),
        [
            "config/sub/deep/x.toml",
            "datapacks/d.zip",
            "mods/a.jar",
            "mods/b.jar.disabled",
            "resourcepacks/r.zip",
            "shaderpacks/s.zip",
        ]
    );
    assert!(listing.problems.is_empty());
}

#[test]
fn a_synced_name_that_is_a_file_is_not_walked() {
    let root = scratch("walk-root-file");
    put(&root, "mods", b"not a folder");
    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert!(listing.files.is_empty());
}

#[test]
fn sizes_and_times_are_read() {
    let root = scratch("walk-meta");
    let file = put(&root, "config/a.txt", b"hello");
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_123);
    fs::File::options()
        .write(true)
        .open(&file)
        .expect("opens")
        .set_modified(time)
        .expect("sets the time");
    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert_eq!(listing.files[0].size, 5);
    assert_eq!(listing.files[0].mtime_ms, 1_700_000_000_123);
}

#[test]
fn files_that_clash_by_case_are_both_left_out() {
    let root = scratch("walk-case");
    put(&root, "mods/Clash.jar", b"1");
    put(&root, "mods/clash.jar", b"2");
    put(&root, "mods/other.jar", b"3");
    let names = fs::read_dir(root.join("mods")).expect("reads").count();
    if names < 3 {
        // A case-insensitive filesystem holds one file for both names; the pure rule is tested in path.rs.
        return;
    }
    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert_eq!(paths(&listing), ["mods/other.jar"]);
    assert_eq!(
        listing.problems,
        [
            Problem {
                path: "mods/Clash.jar".into(),
                reason: Reason::CaseClash
            },
            Problem {
                path: "mods/clash.jar".into(),
                reason: Reason::CaseClash
            },
        ]
    );
}

#[cfg(unix)]
#[test]
fn bad_names_on_disk_become_problems() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let root = scratch("walk-bad-names");
    put(&root, "config/a:b.txt", b"1");
    put(&root, "config/CON.txt", b"2");
    put(&root, "config/dot.", b"3");
    put(&root, "config/good.txt", b"4");
    // APFS refuses a name that is not UTF-8, so macOS cannot hold such a file to list.
    let holds_any_bytes = !cfg!(target_os = "macos");
    if holds_any_bytes {
        fs::write(root.join("config").join(OsStr::from_bytes(b"bad\xff.txt")), b"5").expect("writes");
    }
    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert_eq!(paths(&listing), ["config/good.txt"]);
    let reasons: Vec<Reason> = listing.problems.iter().map(|problem| problem.reason).collect();
    let mut expected = vec![Reason::ReservedName, Reason::ForbiddenCharacter];
    if holds_any_bytes {
        expected.push(Reason::NotUtf8);
    }
    expected.push(Reason::TrailingDotOrSpace);
    assert_eq!(reasons, expected);
}

#[cfg(unix)]
#[test]
fn file_links_are_followed_and_folder_links_are_not() {
    use std::os::unix::fs::symlink;

    let root = scratch("walk-links");
    let outside = scratch("walk-links-outside");
    let target = put(&outside, "shared.jar", b"shared bytes");
    put(&outside, "folder/inner.jar", b"inner");
    fs::create_dir_all(root.join("mods")).expect("makes mods");
    symlink(&target, root.join("mods/linked.jar")).expect("links the file");
    symlink(outside.join("folder"), root.join("mods/folder")).expect("links the folder");
    symlink(outside.join("missing"), root.join("mods/broken.jar")).expect("links nothing");
    symlink(outside.join("folder"), root.join("config")).expect("links a synced root");

    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert_eq!(paths(&listing), ["mods/linked.jar"]);
    assert_eq!(listing.files[0].size, 12);
}

#[cfg(windows)]
#[test]
fn file_links_are_followed_where_windows_allows_them() {
    use std::os::windows::fs::{symlink_dir, symlink_file};

    let root = scratch("walk-links");
    let outside = scratch("walk-links-outside");
    let target = put(&outside, "shared.jar", b"shared bytes");
    put(&outside, "folder/inner.jar", b"inner");
    fs::create_dir_all(root.join("mods")).expect("makes mods");
    if symlink_file(&target, root.join("mods/linked.jar")).is_err() {
        // Making links needs Developer Mode or elevation on Windows.
        return;
    }
    symlink_dir(outside.join("folder"), root.join("mods/folder")).expect("links the folder");
    let listing = list(&root, &AtomicBool::new(false)).expect("lists");
    assert_eq!(paths(&listing), ["mods/linked.jar"]);
    assert_eq!(listing.files[0].size, 12);
}

#[test]
fn a_set_cancel_flag_stops_the_listing() {
    let root = scratch("walk-cancel");
    put(&root, "mods/a.jar", b"1");
    assert!(matches!(list(&root, &AtomicBool::new(true)), Err(Error::Cancelled)));
}

#[test]
fn more_than_the_limit_is_refused() {
    assert_eq!(MAX_FILES, 50_000);
    let root = scratch("walk-limit");
    for i in 0..4 {
        put(&root, &format!("mods/{i}.jar"), b"");
    }
    let cancel = AtomicBool::new(false);
    assert_eq!(list_at_most(&root, &cancel, 4).expect("four fit").files.len(), 4);
    assert!(matches!(list_at_most(&root, &cancel, 3), Err(Error::TooManyFiles)));
}
