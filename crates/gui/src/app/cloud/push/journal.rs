//! The push journal: `<instance>/.lodestone/sync-push.json`, written once a push has begun its upload and removed when it
//! ends. A launcher that stops mid-push finds it at the next start, so the push can carry on with the same session
//! instead of beginning again and sending every blob a second time.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::Target;

/// The journal's format. A journal of another format is ignored.
const FORMAT: u32 = 1;

/// A push under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    pub format: u32,
    /// The upload session the push began.
    pub upload_id: String,
    /// When the session ends, in seconds since the Unix epoch.
    pub expires_at_unix: i64,
    /// The manifest's fingerprint ([`super::plan::digest`]).
    pub digest: String,
    /// What the push is for.
    pub target: Target,
}

impl Journal {
    pub fn new(upload_id: String, expires_at_unix: i64, digest: String, target: Target) -> Self {
        Self {
            format: FORMAT,
            upload_id,
            expires_at_unix,
            digest,
            target,
        }
    }
}

/// Where an instance's journal lives.
pub fn path(instance_dir: &Path) -> PathBuf {
    instance_dir.join(".lodestone").join("sync-push.json")
}

/// The instance's journal, or `None` when there is none or it cannot be read.
pub fn load(instance_dir: &Path) -> Option<Journal> {
    let text = std::fs::read_to_string(path(instance_dir)).ok()?;
    serde_json::from_str::<Journal>(&text).ok().filter(|journal| journal.format == FORMAT)
}

/// Writes the journal in one step, so a crash leaves the old one or the new one.
pub fn save(instance_dir: &Path, journal: &Journal) -> io::Result<()> {
    let path = path(instance_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_vec_pretty(journal).map_err(io::Error::other)?;
    lodestone_fs::write_atomic(&path, &text)
}

/// Removes the journal. A journal that is already gone is not an error.
pub fn remove(instance_dir: &Path) {
    match std::fs::remove_file(path(instance_dir)) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!("The push journal could not be removed: {error}"),
    }
}

/// An ISO 8601 time from the API, in seconds since the Unix epoch.
pub fn unix_time(iso: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(iso).ok().map(|time| time.timestamp())
}

#[cfg(test)]
#[path = "../../../../tests/app/cloud/push/journal.rs"]
mod tests;
