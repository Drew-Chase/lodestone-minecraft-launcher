//! Streams a file through SHA-256.

use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use crate::Error;

/// The read buffer's size.
pub(crate) const BUFFER: usize = 64 * 1024;

/// Hashes the file at `path` through `buffer`, checking `cancel` between reads. Returns the digest in lowercase hex and
/// the number of bytes read.
pub(crate) fn sha256_file(path: &Path, buffer: &mut [u8], cancel: &AtomicBool) -> Result<(String, u64), Error> {
    let mut file = File::open(path).map_err(Error::io(path))?;
    let mut hasher = Sha256::new();
    let mut read = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let count = match file.read(buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(Error::io(path)(error)),
        };
        hasher.update(&buffer[..count]);
        read += count as u64;
    }
    Ok((to_hex(&hasher.finalize()), read))
}

/// Lowercase hex of `bytes`.
pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push(DIGITS[usize::from(byte >> 4)] as char);
        hex.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    hex
}

#[cfg(test)]
#[path = "../tests/hash.rs"]
mod tests;
