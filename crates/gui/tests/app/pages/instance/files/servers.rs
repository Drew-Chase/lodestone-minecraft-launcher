//! Tests for `pages/instance/files/servers.rs`, kept out of the source file. They are compiled as the `tests` child module of
//! `servers`.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::write::GzEncoder;
use serde::Serialize;

use super::*;

/// A fresh folder under the system temp directory, named for the test.
fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lodestone-servers-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("scratch folder");
    path
}

/// Writes `servers.dat` in `folder` with `contents`.
fn write_list(folder: &Path, contents: &[u8]) {
    fs::write(folder.join("servers.dat"), contents).expect("list writes");
}

/// The list the game writes: an unnamed root that holds `servers`.
#[derive(Serialize)]
struct TestList {
    servers: Vec<TestServer>,
}

/// One entry of the list, with the keys a test sets.
#[derive(Serialize)]
struct TestServer {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    ip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    /// A byte flag the game writes as well, which the reader does not use.
    #[serde(rename = "acceptTextures")]
    accept_textures: i8,
}

fn entry(name: Option<&str>, ip: &str, icon: Option<String>) -> TestServer {
    TestServer {
        name: name.map(str::to_owned),
        ip: ip.to_owned(),
        icon,
        accept_textures: 1,
    }
}

fn list_bytes(servers: Vec<TestServer>) -> Vec<u8> {
    fastnbt::to_bytes(&TestList { servers }).expect("nbt encodes")
}

fn gzipped(nbt: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(nbt).expect("gzip writes");
    encoder.finish().expect("gzip finishes")
}

/// Bytes shaped like a PNG, base64 encoded the way the game keeps an icon.
fn icon_text() -> String {
    STANDARD.encode(b"\x89PNG\r\n\x1a\nicon")
}

#[test]
fn the_list_gives_each_server_its_name_address_and_icon_in_its_order() {
    let root = scratch("order");
    write_list(
        &root,
        &list_bytes(vec![
            entry(Some("Hub"), "mc.example.net", Some(icon_text())),
            entry(Some("Creative"), "192.168.1.42:25565", None),
        ]),
    );
    let servers = scan(&root);
    let names: Vec<&str> = servers.iter().map(|server| server.name.as_str()).collect();
    assert_eq!(names, ["Hub", "Creative"]);
    assert_eq!(servers[0].address, "mc.example.net");
    assert_eq!(servers[1].address, "192.168.1.42:25565");
    assert!(servers[0].icon.is_some());
    assert!(servers[1].icon.is_none());
    fs::remove_dir_all(&root).ok();
}

#[test]
fn a_server_without_a_name_is_named_by_its_address() {
    let root = scratch("unnamed");
    write_list(
        &root,
        &list_bytes(vec![entry(None, "mc.example.net", None), entry(Some("  "), "play.example.net", None)]),
    );
    let names: Vec<String> = scan(&root).into_iter().map(|server| server.name).collect();
    assert_eq!(names, ["mc.example.net", "play.example.net"]);
    fs::remove_dir_all(&root).ok();
}

#[test]
fn an_entry_without_an_address_is_left_out() {
    let root = scratch("no-address");
    write_list(
        &root,
        &list_bytes(vec![entry(Some("Nowhere"), "", None), entry(Some("Hub"), "mc.example.net", None)]),
    );
    let addresses: Vec<String> = scan(&root).into_iter().map(|server| server.address).collect();
    assert_eq!(addresses, ["mc.example.net"]);
    fs::remove_dir_all(&root).ok();
}

#[test]
fn an_icon_with_the_data_url_prefix_decodes_and_a_broken_one_gives_none() {
    let root = scratch("icons");
    let prefixed = format!("data:image/png;base64,{}", icon_text());
    write_list(
        &root,
        &list_bytes(vec![
            entry(Some("Prefixed"), "a.example", Some(prefixed)),
            entry(Some("Broken"), "b.example", Some("not base64!".to_owned())),
        ]),
    );
    let servers = scan(&root);
    assert!(servers[0].icon.is_some());
    assert!(servers[1].icon.is_none());
    fs::remove_dir_all(&root).ok();
}

#[test]
fn a_gzipped_list_reads_the_same_as_a_plain_one() {
    let root = scratch("gzipped");
    write_list(&root, &gzipped(&list_bytes(vec![entry(Some("Hub"), "mc.example.net", None)])));
    let servers = scan(&root);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].name, "Hub");
    assert_eq!(servers[0].address, "mc.example.net");
    fs::remove_dir_all(&root).ok();
}

#[test]
fn a_missing_or_broken_list_lists_no_servers() {
    let root = scratch("missing");
    assert!(scan(&root).is_empty());
    write_list(&root, b"not nbt at all");
    assert!(scan(&root).is_empty());
    fs::remove_dir_all(&root).ok();
}

#[test]
fn the_search_matches_a_name_or_an_address_read_in_lower_case() {
    let server = ServerFile {
        name: "Ad Astra".to_owned(),
        address: "play.astra.net".to_owned(),
        icon: None,
    };
    assert!(server.matches(""));
    assert!(server.matches("astra"));
    assert!(server.matches("play.astra"));
    assert!(!server.matches("hub"));
}

#[test]
fn add_creates_the_list_when_the_instance_has_none() {
    let root = scratch("add-new");

    add(&root, "Hub", "mc.example.net").expect("the server is added");

    let servers = scan(&root);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0].name, "Hub");
    assert_eq!(servers[0].address, "mc.example.net");
    fs::remove_dir_all(&root).ok();
}

#[test]
fn add_keeps_the_servers_already_listed_and_the_tags_they_carry() {
    let root = scratch("add-keeps");
    write_list(&root, &list_bytes(vec![entry(Some("Hub"), "mc.example.net", Some(icon_text()))]));

    add(&root, "Creative", "192.168.1.42:25565").expect("the server is added");

    let servers = scan(&root);
    let names: Vec<&str> = servers.iter().map(|server| server.name.as_str()).collect();
    assert_eq!(names, ["Hub", "Creative"]);
    assert!(servers[0].icon.is_some(), "the icon the game kept survives the write");
    let bytes = fs::read(root.join("servers.dat")).expect("the list reads");
    let file: HashMap<String, Value> = fastnbt::from_bytes(&bytes).expect("the list decodes");
    let Value::List(list) = &file["servers"] else {
        panic!("the servers tag is a list");
    };
    let Value::Compound(first) = &list[0] else {
        panic!("an entry is a compound");
    };
    assert_eq!(
        first.get("acceptTextures"),
        Some(&Value::Byte(1)),
        "a tag the launcher does not read is kept"
    );
    fs::remove_dir_all(&root).ok();
}

#[test]
fn add_refuses_an_address_the_list_already_holds_and_leaves_the_list_alone() {
    let root = scratch("add-duplicate");
    write_list(&root, &list_bytes(vec![entry(Some("Hub"), "mc.example.net", None)]));
    let before = fs::read(root.join("servers.dat")).expect("the list reads");

    assert_eq!(add(&root, "Again", "MC.example.net:25565"), Err(AddError::AlreadyListed));

    assert_eq!(fs::read(root.join("servers.dat")).expect("the list reads"), before);
    assert!(!root.join("servers.dat_old").exists(), "nothing was written, so nothing was kept aside");
    fs::remove_dir_all(&root).ok();
}

#[test]
fn add_leaves_a_list_that_does_not_decode_as_it_is() {
    let root = scratch("add-unreadable");
    write_list(&root, b"not nbt at all");

    assert_eq!(add(&root, "Hub", "mc.example.net"), Err(AddError::Unreadable));

    assert_eq!(fs::read(root.join("servers.dat")).expect("the list reads"), b"not nbt at all");
    assert!(!root.join("servers.dat_old").exists());
    fs::remove_dir_all(&root).ok();
}

#[test]
fn add_keeps_the_list_it_replaces_as_servers_dat_old() {
    let root = scratch("add-backup");
    write_list(&root, &list_bytes(vec![entry(Some("Hub"), "mc.example.net", None)]));
    let before = fs::read(root.join("servers.dat")).expect("the list reads");

    add(&root, "Creative", "192.168.1.42").expect("the server is added");

    assert_eq!(fs::read(root.join("servers.dat_old")).expect("the copy reads"), before);
    assert_eq!(scan(&root).len(), 2);
    fs::remove_dir_all(&root).ok();
}

#[test]
fn add_writes_a_gzipped_list_back_plain_as_the_game_does() {
    let root = scratch("add-gzipped");
    write_list(&root, &gzipped(&list_bytes(vec![entry(Some("Hub"), "mc.example.net", None)])));

    add(&root, "Creative", "192.168.1.42").expect("the server is added");

    let bytes = fs::read(root.join("servers.dat")).expect("the list reads");
    assert!(!bytes.starts_with(&[0x1f, 0x8b]), "the game reads a plain list, so the write is plain");
    assert_eq!(scan(&root).len(), 2);
    fs::remove_dir_all(&root).ok();
}

#[test]
fn add_to_an_instance_folder_that_is_missing_creates_nothing() {
    let parent = scratch("add-missing");
    let root = parent.join("gone");

    assert!(matches!(add(&root, "Hub", "mc.example.net"), Err(AddError::Io(_))));

    assert!(!root.exists());
    fs::remove_dir_all(&parent).ok();
}
