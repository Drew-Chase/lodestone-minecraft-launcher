//! Lists the files under the synced folders. A symbolic link to a file is listed as the file; a link to a folder is left
//! out, since it may lead anywhere, as the import copy (`install/copy.rs` in the gui crate) does.

use std::fs::{self, Metadata};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use tracing::debug;

use crate::path::{self, Problem, Reason};
use crate::{Error, MAX_FILES, SYNCED_ROOTS};

/// A file that passed the path rules, before it is hashed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    /// The path inside the instance, with `/` separators.
    pub path: String,
    /// Where the bytes are read from.
    pub source: PathBuf,
    /// The size when listed.
    pub size: u64,
    /// The modification time when listed, in milliseconds since the Unix epoch.
    pub mtime_ms: i64,
}

/// The synced files and the ones left out, each sorted by path.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    pub files: Vec<Listed>,
    pub problems: Vec<Problem>,
}

/// A folder still to read: where it is, its path inside the instance, and whether every name on the way was UTF-8.
struct Pending {
    folder: PathBuf,
    prefix: String,
    utf8: bool,
}

/// Lists the files under each of the instance's synced folders.
pub(crate) fn list(root: &Path, cancel: &AtomicBool) -> Result<Listing, Error> {
    list_at_most(root, cancel, MAX_FILES)
}

/// Lists the files under the synced folders, refusing more than `limit` of them.
fn list_at_most(root: &Path, cancel: &AtomicBool, limit: usize) -> Result<Listing, Error> {
    let mut listing = Listing::default();
    for name in SYNCED_ROOTS {
        let folder = root.join(name);
        match fs::symlink_metadata(&folder) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                debug!("{} is not a folder, so it does not sync", folder.display());
                continue;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(Error::io(&folder)(error)),
        }
        let mut pending = vec![Pending {
            folder,
            prefix: name.to_string(),
            utf8: true,
        }];
        while let Some(next) = pending.pop() {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            read_folder(next, &mut pending, &mut listing, limit)?;
        }
    }
    mark_case_clashes(&mut listing);
    listing.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    listing.problems.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(listing)
}

/// Reads one folder: its files go to the listing and its folders to `pending`.
fn read_folder(next: Pending, pending: &mut Vec<Pending>, listing: &mut Listing, limit: usize) -> Result<(), Error> {
    let entries = fs::read_dir(&next.folder).map_err(Error::io(&next.folder))?;
    for entry in entries {
        let entry = entry.map_err(Error::io(&next.folder))?;
        let source = entry.path();
        let raw = entry.file_name();
        let utf8 = next.utf8 && raw.to_str().is_some();
        let name = raw.to_string_lossy();
        let path = format!("{}/{name}", next.prefix);
        let kind = entry.file_type().map_err(Error::io(&source))?;

        let meta = if kind.is_dir() {
            pending.push(Pending {
                folder: source,
                prefix: path,
                utf8,
            });
            continue;
        } else if kind.is_symlink() {
            match fs::metadata(&source) {
                Ok(meta) if meta.is_file() => meta,
                Ok(_) => {
                    debug!("{} links to a folder, so it does not sync", source.display());
                    continue;
                }
                Err(error) => {
                    debug!("{} is a broken link, so it does not sync: {error}", source.display());
                    continue;
                }
            }
        } else if kind.is_file() {
            entry.metadata().map_err(Error::io(&source))?
        } else {
            continue;
        };

        let verdict = if utf8 { path::check(&path) } else { Err(Reason::NotUtf8) };
        match verdict {
            Ok(()) => {
                if listing.files.len() >= limit {
                    return Err(Error::TooManyFiles);
                }
                let mtime_ms = mtime_ms(&meta).map_err(Error::io(&source))?;
                listing.files.push(Listed {
                    path,
                    source,
                    size: meta.len(),
                    mtime_ms,
                });
            }
            Err(reason) => listing.problems.push(Problem { path, reason }),
        }
    }
    Ok(())
}

/// Moves every file whose path clashes by case with another's into the problems.
fn mark_case_clashes(listing: &mut Listing) {
    let clashes = path::case_clashes(listing.files.iter().map(|listed| listed.path.as_str()));
    if !clashes.contains(&true) {
        return;
    }
    let files = std::mem::take(&mut listing.files);
    for (listed, clashes) in files.into_iter().zip(clashes) {
        if clashes {
            listing.problems.push(Problem {
                path: listed.path,
                reason: Reason::CaseClash,
            });
        } else {
            listing.files.push(listed);
        }
    }
}

/// A file's modification time in milliseconds since the Unix epoch, negative before it.
pub(crate) fn mtime_ms(meta: &Metadata) -> io::Result<i64> {
    let modified = meta.modified()?;
    Ok(match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |millis| -millis),
    })
}

#[cfg(test)]
#[path = "../tests/walk.rs"]
mod tests;
