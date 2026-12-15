//! The pull's decisions, kept free of the network and the disk so they are tested on their own: which files to fetch, which to
//! remove, and the record of what the mirror placed.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use lodestone_api::model::VersionFile;
use lodestone_sync::{FileEntry, SYNCED_ROOTS};
use serde::{Deserialize, Serialize};

/// The record file's format, so a later launcher can read an older one.
const FORMAT: u32 = 1;

/// What the last pull laid down: each path it placed and the digest it placed there. Only these files may later be removed by a
/// pull, so a mod the player added by hand is never deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub format: u32,
    pub version_id: Option<u64>,
    pub files: BTreeMap<String, String>,
}

impl Placed {
    /// The record after a pull of `version_id` that laid down `files`.
    pub fn of(version_id: u64, files: &[VersionFile]) -> Self {
        Self {
            format: FORMAT,
            version_id: Some(version_id),
            files: files.iter().map(|file| (file.path.clone(), file.sha256.clone())).collect(),
        }
    }
}

/// Why a pull refuses a version before it touches the instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A path that climbs out of the instance, is absolute, or names a folder outside the synced ones.
    Unsafe(String),
}

/// What a pull does to the instance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// The files to fetch and write, because the instance lacks them or holds other bytes there.
    pub fetch: Vec<VersionFile>,
    /// Paths to remove: files an earlier pull placed, still as it placed them, that the version no longer has.
    pub remove: Vec<String>,
    /// Files the instance already holds as the version has them.
    pub unchanged: usize,
}

impl Plan {
    /// The bytes the fetch moves, counting each digest once, since one download serves every path that shares it.
    pub fn bytes(&self) -> u64 {
        let mut seen = BTreeSet::new();
        self.fetch
            .iter()
            .filter(|file| seen.insert(file.sha256.as_str()))
            .map(|file| file.size)
            .sum()
    }
}

/// True when `path` (with `/` between folders) stays inside the instance and under one of the synced folders. The API checks
/// paths too; a mirror checks again, since a version is written by another account.
pub fn safe_path(path: &str) -> bool {
    // Split by hand: `Path::components` drops `.` segments and reads `C:` as a prefix, and both must be refused, not skipped.
    if path.contains(['\\', ':', '\0']) {
        return false;
    }
    let mut segments = path.split('/');
    let first = segments.next().unwrap_or_default();
    if !SYNCED_ROOTS.contains(&first) {
        return false;
    }
    let mut rest = 0;
    for segment in segments {
        if segment.is_empty() || segment == "." || segment == ".." {
            return false;
        }
        rest += 1;
    }
    rest > 0
}

/// The pull of `remote` onto an instance whose synced files are `local`, given what the last pull `placed`.
pub fn plan(remote: &[VersionFile], local: &[FileEntry], placed: &Placed) -> Result<Plan, Refusal> {
    if let Some(bad) = remote.iter().find(|file| !safe_path(&file.path)) {
        return Err(Refusal::Unsafe(bad.path.clone()));
    }
    let held: HashMap<&str, &str> = local.iter().map(|file| (file.path.as_str(), file.sha256.as_str())).collect();
    let wanted: BTreeSet<&str> = remote.iter().map(|file| file.path.as_str()).collect();

    let mut out = Plan::default();
    for file in remote {
        if held.get(file.path.as_str()) == Some(&file.sha256.as_str()) {
            out.unchanged += 1;
        } else {
            out.fetch.push(file.clone());
        }
    }
    for (path, sha256) in &held {
        let ours = placed.files.get(*path).is_some_and(|placed| placed == sha256);
        if ours && !wanted.contains(path) {
            out.remove.push((*path).to_owned());
        }
    }
    out.remove.sort();
    Ok(out)
}

#[cfg(test)]
#[path = "../../../../tests/app/cloud/pull/plan.rs"]
mod tests;
