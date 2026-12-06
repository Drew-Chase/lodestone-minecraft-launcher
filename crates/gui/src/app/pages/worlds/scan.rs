//! The saves, backups and downloads the Worlds page lists, read on the blocking pool.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

use crate::app::pages::discover::Source as Platform;
use crate::app::pages::instance::files::{self, BackupFile, WorldFile};
use crate::app::perf;
use crate::app::shared_library::{self, SharedEntry};
use crate::app::world_shared::is_world_archive;

/// An instance whose saves the page lists.
#[derive(Debug, Clone)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    /// The instance's folder, which holds `saves/`.
    pub folder: PathBuf,
}

/// One save on the Worlds page, and the instance it belongs to.
#[derive(Debug, Clone)]
pub struct WorldEntry {
    pub instance_id: String,
    pub instance_name: String,
    pub mc_version: String,
    pub world: WorldFile,
}

impl WorldEntry {
    /// Whether the save's name, its seed or its instance's name contains `query`, which is lower case.
    pub fn matches(&self, query: &str) -> bool {
        self.world.matches(query) || self.instance_name.to_lowercase().contains(query)
    }

    /// The line under the save's name: the instance, then the version the save was last written by, or the
    /// instance's own version when the save names none.
    pub fn subtitle(&self) -> String {
        let version = self.world.version.as_deref().unwrap_or(self.mc_version.as_str());
        format!("{} · {}", self.instance_name, version)
    }
}

/// Every save of every source, grouped by source in the order the sources come, and each source's own order.
pub fn scan_all(sources: &[Source]) -> Vec<WorldEntry> {
    let _scope = perf::scope("io.scan_all_worlds");
    sources
        .iter()
        .flat_map(|source| {
            files::scan_worlds(&source.folder).into_iter().map(move |world| WorldEntry {
                instance_id: source.id.clone(),
                instance_name: source.name.clone(),
                mc_version: source.mc_version.clone(),
                world,
            })
        })
        .collect()
}

/// One backup on the Worlds page, and the instance it belongs to.
#[derive(Debug, Clone)]
pub struct BackupEntry {
    pub instance_id: String,
    pub instance_name: String,
    pub backup: BackupFile,
}

impl BackupEntry {
    /// Whether the save's folder name or its instance's name contains `query`, which is lower case.
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.backup.folder.to_lowercase().contains(query) || self.instance_name.to_lowercase().contains(query)
    }
}

/// Every backup of every source, newest first across the instances.
pub fn scan_backups(sources: &[Source]) -> Vec<BackupEntry> {
    let mut backups: Vec<BackupEntry> = sources
        .iter()
        .flat_map(|source| {
            files::scan_backups(&source.folder).into_iter().map(move |backup| BackupEntry {
                instance_id: source.id.clone(),
                instance_name: source.name.clone(),
                backup,
            })
        })
        .collect();
    backups.sort_by_key(|entry| std::cmp::Reverse(entry.backup.taken));
    backups
}

/// One world the Discover page downloaded into the shared worlds folder. It belongs to no instance, so any instance can
/// import it.
#[derive(Debug, Clone)]
pub struct DownloadEntry {
    /// The zip, and the download's folder when the zip is in one.
    pub entry: SharedEntry,
    /// The zip's size in bytes.
    pub size_bytes: u64,
    /// When the zip was last written, which is when its download finished.
    pub downloaded: Option<DateTime<Local>>,
}

impl DownloadEntry {
    /// The world's name: the zip's file name without its extension, as the instance's shared dialog names it.
    pub fn name(&self) -> String {
        shared_library::world_name(&self.entry)
    }

    /// Whether the world's name contains `query`, which is lower case. An empty query matches every download.
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.name().to_lowercase().contains(query)
    }

    /// The name of the platform the download came from, read from the `<platform>-…` prefix of its folder. A loose zip
    /// came from no folder, so it has none.
    pub fn platform(&self) -> Option<&'static str> {
        let prefix = self.entry.download.as_deref()?.split('-').next()?;
        Platform::from_key(prefix).map(Platform::name)
    }
}

/// Each zip in a download's folder under `shared_worlds`, and each loose zip there, newest first, with its size and when
/// it was last written. A folder that cannot be read lists none.
pub fn scan_downloads(shared_worlds: &Path) -> Vec<DownloadEntry> {
    let _scope = perf::scope("io.scan_downloads");
    let mut downloads: Vec<DownloadEntry> = shared_library::entries(shared_worlds)
        .into_iter()
        .filter(is_world_archive)
        .map(|entry| {
            let meta = std::fs::metadata(&entry.path).ok();
            DownloadEntry {
                size_bytes: meta.as_ref().map_or(0, std::fs::Metadata::len),
                downloaded: meta.and_then(|meta| meta.modified().ok()).map(DateTime::<Local>::from),
                entry,
            }
        })
        .collect();
    downloads.sort_by_key(|download| std::cmp::Reverse(download.downloaded));
    downloads
}

/// What the Worlds page lists: the saves, the backups and the downloads, read in one pass.
#[derive(Debug, Clone, Default)]
pub struct Scan {
    pub worlds: Vec<WorldEntry>,
    pub backups: Vec<BackupEntry>,
    pub downloads: Vec<DownloadEntry>,
}

impl Scan {
    /// Reads the saves and the backups of every source, and the downloads in `shared_worlds`.
    pub fn read(sources: &[Source], shared_worlds: &Path) -> Self {
        Self {
            worlds: scan_all(sources),
            backups: scan_backups(sources),
            downloads: scan_downloads(shared_worlds),
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/pages/worlds/scan.rs"]
mod tests;
