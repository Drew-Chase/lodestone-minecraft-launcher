//! Remembers each synced file's digest with the size and modification time it was taken at, so a build reads only the
//! files that changed. The cache lives in `<instance>/.lodestone/sync-hashes.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

/// The cache file's format version. A file with another version is ignored.
const VERSION: u32 = 1;

/// One file's remembered digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedHash {
    /// The size the digest was taken at.
    pub size: u64,
    /// The modification time the digest was taken at, in milliseconds since the Unix epoch.
    pub mtime_ms: i64,
    /// The SHA-256 in lowercase hex.
    pub sha256: String,
}

/// The digests of an instance's synced files, keyed by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HashCache {
    entries: BTreeMap<String, CachedHash>,
}

/// The file's layout on disk.
#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    files: BTreeMap<String, CachedHash>,
}

impl HashCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cache file of the instance at `instance_root`.
    pub fn file_path(instance_root: &Path) -> PathBuf {
        instance_root.join(".lodestone").join("sync-hashes.json")
    }

    /// Reads the instance's cache. A missing file gives an empty cache, and so does an unreadable or outdated one, which
    /// is logged: the cache only saves work, so losing it costs a rehash and nothing else.
    pub fn load(instance_root: &Path) -> Self {
        let path = Self::file_path(instance_root);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Self::new(),
            Err(error) => {
                warn!("could not read the sync hash cache {}: {error}", path.display());
                return Self::new();
            }
        };
        match serde_json::from_slice::<Stored>(&bytes) {
            Ok(stored) if stored.version == VERSION => Self { entries: stored.files },
            Ok(stored) => {
                warn!(
                    "ignoring the sync hash cache {}: version {} is not {VERSION}",
                    path.display(),
                    stored.version
                );
                Self::new()
            }
            Err(error) => {
                warn!("ignoring the sync hash cache {}: {error}", path.display());
                Self::new()
            }
        }
    }

    /// Writes the cache to the instance's `.lodestone` folder, through a `.tmp` file renamed over the old one, so a crash
    /// mid-write never leaves a torn file.
    pub fn save(&self, instance_root: &Path) -> io::Result<()> {
        let path = Self::file_path(instance_root);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let stored = Stored {
            version: VERSION,
            files: self.entries.clone(),
        };
        let bytes = serde_json::to_vec(&stored).map_err(io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, &path).inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
    }

    /// The digest remembered for `path`, if it was taken at this size and modification time.
    pub fn lookup(&self, path: &str, size: u64, mtime_ms: i64) -> Option<&str> {
        self.entries
            .get(path)
            .filter(|cached| cached.size == size && cached.mtime_ms == mtime_ms)
            .map(|cached| cached.sha256.as_str())
    }

    /// Remembers a digest, replacing any earlier one for the path.
    pub fn insert(&mut self, path: String, size: u64, mtime_ms: i64, sha256: String) {
        self.entries.insert(path, CachedHash { size, mtime_ms, sha256 });
    }

    /// The remembered entry for `path`, whatever its size and time.
    pub fn get(&self, path: &str) -> Option<&CachedHash> {
        self.entries.get(path)
    }

    /// Keeps only the entries whose paths `keep` accepts.
    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.entries.retain(|path, _| keep(path));
    }

    /// How many files the cache remembers.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache remembers nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
#[path = "../tests/cache.rs"]
mod tests;
