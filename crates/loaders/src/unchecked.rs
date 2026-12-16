//! A copy of a Forge-style installer that does not check the hashes of the files its processors write (private).
//!
//! The install profile names a SHA-1 for some processor outputs, which are jars the processors compress on this machine.
//! Their bytes depend on the zlib inside the Java that runs them, so a Java on a system whose zlib is zlib-ng (Fedora, and
//! Arch-based systems) writes the same classes in different bytes, and the installer rejects its own work. The hashes of
//! everything the installer downloads are still checked: only the outputs built here are not.

use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::error::LoaderError;

/// The installer's entry that lists the processors and the outputs they must write.
const PROFILE: &str = "install_profile.json";

/// The copy on disk, removed when this is dropped.
pub(crate) struct UncheckedInstaller {
    path: PathBuf,
}

impl UncheckedInstaller {
    /// Writes the copy beside `installer`, on the blocking pool.
    pub(crate) async fn create(loader: &'static str, installer: &Path) -> Result<Self, LoaderError> {
        let source = installer.to_path_buf();
        let copy = Self {
            path: installer.with_extension("unchecked.jar"),
        };
        let target = copy.path.clone();
        let written = tokio::task::spawn_blocking(move || write_copy(&source, &target))
            .await
            .unwrap_or_else(|error| Err(error.into()));
        written.map_err(|error| LoaderError::InstallerUnreadable {
            loader,
            path: installer.to_path_buf(),
            detail: error.to_string(),
        })?;
        Ok(copy)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for UncheckedInstaller {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Copies `source` to `target` with the output hashes taken out of its profile. The jar's signature goes too, since it no
/// longer matches the profile and Java refuses to read an entry that fails its signature.
fn write_copy(source: &Path, target: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut archive = ZipArchive::new(File::open(source)?)?;
    let mut writer = ZipWriter::new(File::create(target)?);
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let name = entry.name()?.into_owned();
        if is_signature(&name) {
            continue;
        }
        if name == PROFILE {
            let mut profile: Value = serde_json::from_reader(&mut entry)?;
            drop_outputs(&mut profile);
            writer.start_file(PROFILE, SimpleFileOptions::default())?;
            serde_json::to_writer(&mut writer, &profile)?;
        } else {
            writer.raw_copy_file(entry)?;
        }
    }
    writer.finish()?;
    Ok(())
}

/// Whether a jar entry is part of its signature: a signature file or its block, directly under `META-INF/`.
fn is_signature(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper
        .strip_prefix("META-INF/")
        .is_some_and(|file| !file.contains('/') && [".SF", ".RSA", ".DSA", ".EC"].iter().any(|end| file.ends_with(end)))
}

/// Removes the outputs each processor is checked against. A processor without any always runs and is not checked.
fn drop_outputs(profile: &mut Value) {
    let processors = profile.get_mut("processors").and_then(Value::as_array_mut);
    for processor in processors.into_iter().flatten() {
        if let Some(processor) = processor.as_object_mut() {
            processor.remove("outputs");
        }
    }
}

#[cfg(test)]
#[path = "../tests/unchecked.rs"]
mod tests;
