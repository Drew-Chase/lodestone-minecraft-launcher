use std::sync::atomic::AtomicBool;

use super::*;
use crate::support::{put, scratch};

#[test]
fn hashes_a_small_file() {
    let root = scratch("hash-small");
    let path = put(&root, "abc", b"abc");
    let mut buffer = vec![0; BUFFER];
    let (hex, read) = sha256_file(&path, &mut buffer, &AtomicBool::new(false)).expect("hashes");
    assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(read, 3);
}

#[test]
fn hashes_a_file_larger_than_the_buffer_in_one_digest() {
    let root = scratch("hash-large");
    let bytes: Vec<u8> = (0..BUFFER * 3 + 17).map(|i| (i % 251) as u8).collect();
    let path = put(&root, "large", &bytes);
    let mut buffer = vec![0; BUFFER];
    let (hex, read) = sha256_file(&path, &mut buffer, &AtomicBool::new(false)).expect("hashes");
    assert_eq!(hex, to_hex(&Sha256::digest(&bytes)));
    assert_eq!(read, bytes.len() as u64);
}

#[test]
fn a_set_cancel_flag_stops_the_read() {
    let root = scratch("hash-cancel");
    let path = put(&root, "file", b"data");
    let mut buffer = vec![0; BUFFER];
    let result = sha256_file(&path, &mut buffer, &AtomicBool::new(true));
    assert!(matches!(result, Err(Error::Cancelled)));
}

#[test]
fn hex_is_lowercase() {
    assert_eq!(to_hex(&[0x00, 0xab, 0x0f, 0xff]), "00ab0fff");
}
