//! Builds the manifest of an instance's synced files: the paths, SHA-256 digests, sizes and modification times that the
//! sync server stores for a version. It has no network or UI code; the push and pull engines call it on the blocking pool.
//!
//! Only the top-level folders in [`SYNCED_ROOTS`] are walked, recursively. A path the server or another platform could
//! not hold is left out of the manifest and reported as a [`Problem`]. Digests are kept in a [`HashCache`] beside the
//! instance, so a file whose size and modification time have not changed is not read again.

mod cache;
mod hash;
mod path;
mod walk;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub use cache::{CachedHash, HashCache};
pub use path::{Problem, Reason};

/// The top-level folders of an instance that sync. Everything else (saves, logs, `.lodestone`, options) stays local.
pub const SYNCED_ROOTS: [&str; 5] = ["mods", "shaderpacks", "resourcepacks", "datapacks", "config"];

/// The most files one manifest may hold, as the server allows (`Manifest::MAX_FILES`).
pub const MAX_FILES: usize = 50_000;

/// The longest path the server accepts, in bytes of UTF-8 (`Manifest::MAX_PATH_BYTES`).
pub const MAX_PATH_BYTES: usize = 512;

/// One synced file, in the form the server's manifest takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// The path inside the instance, with `/` separators, such as `mods/sodium.jar`.
    pub path: String,
    /// The SHA-256 of the file's bytes, in lowercase hex.
    pub sha256: String,
    /// The file's size in bytes.
    pub size: u64,
    /// The file's modification time, in milliseconds since the Unix epoch.
    pub mtime_ms: i64,
}

/// What a build found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Built {
    /// The files that sync, sorted by path.
    pub files: Vec<FileEntry>,
    /// The files left out because of their paths, sorted by path.
    pub problems: Vec<Problem>,
    /// How many files were read and hashed, rather than taken from the cache.
    pub hashed: usize,
}

/// How far a build has come. Every file is listed before any is hashed, so the totals are known from the first report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// The files hashed or found in the cache so far.
    pub files_done: usize,
    /// The files the manifest will hold.
    pub files_total: usize,
    /// The bytes of the files done so far.
    pub bytes_done: u64,
    /// The bytes of every file the manifest will hold.
    pub bytes_total: u64,
}

/// Why a build stopped.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The cancel flag was set.
    #[error("the sync manifest build was cancelled")]
    Cancelled,
    /// A folder or file could not be read.
    #[error("could not read {}: {source}", path.display())]
    Io {
        /// The folder or file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: io::Error,
    },
    /// The synced folders hold more than [`MAX_FILES`] files.
    #[error("the synced folders hold more than {MAX_FILES} files")]
    TooManyFiles,
}

impl Error {
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
        move |source| Error::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Lists and hashes the synced files under the instance folder `root`.
///
/// Each file is looked up in `cache` first, and hashed only when its size or modification time differs from the cached
/// entry; new digests are added to the cache, and entries for files that are no longer there are dropped. `progress` is
/// called once the listing is done and again after each file. `cancel` is checked between folders, files and reads.
///
/// This blocks on disk reads, so run it off the UI thread.
pub fn build(root: &Path, cache: &mut HashCache, cancel: &AtomicBool, mut progress: impl FnMut(Progress)) -> Result<Built, Error> {
    let listing = walk::list(root, cancel)?;
    cache.retain(|path| listing.files.binary_search_by(|listed| listed.path.as_str().cmp(path)).is_ok());

    let mut report = Progress {
        files_done: 0,
        files_total: listing.files.len(),
        bytes_done: 0,
        bytes_total: listing.files.iter().map(|listed| listed.size).sum(),
    };
    progress(report);

    let mut buffer = vec![0u8; hash::BUFFER];
    let mut files = Vec::with_capacity(listing.files.len());
    let mut hashed = 0;
    for listed in listing.files {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let entry = match cache.lookup(&listed.path, listed.size, listed.mtime_ms) {
            Some(sha256) => FileEntry {
                sha256: sha256.to_string(),
                path: listed.path,
                size: listed.size,
                mtime_ms: listed.mtime_ms,
            },
            None => {
                let entry = hash_listed(listed, &mut buffer, cancel)?;
                cache.insert(entry.path.clone(), entry.size, entry.mtime_ms, entry.sha256.clone());
                hashed += 1;
                entry
            }
        };
        report.files_done += 1;
        report.bytes_done += entry.size;
        files.push(entry);
        progress(report);
    }

    Ok(Built {
        files,
        problems: listing.problems,
        hashed,
    })
}

/// Hashes one listed file. A file that changed between the listing and the read is recorded as it was read, so its size
/// always matches its digest.
fn hash_listed(listed: walk::Listed, buffer: &mut [u8], cancel: &AtomicBool) -> Result<FileEntry, Error> {
    let (sha256, read) = hash::sha256_file(&listed.source, buffer, cancel)?;
    let mtime_ms = if read == listed.size {
        listed.mtime_ms
    } else {
        let meta = std::fs::metadata(&listed.source).map_err(Error::io(&listed.source))?;
        walk::mtime_ms(&meta).map_err(Error::io(&listed.source))?
    };
    Ok(FileEntry {
        path: listed.path,
        sha256,
        size: read,
        mtime_ms,
    })
}

#[cfg(test)]
#[path = "../tests/support.rs"]
pub(crate) mod support;

#[cfg(test)]
#[path = "../tests/lib.rs"]
mod tests;
