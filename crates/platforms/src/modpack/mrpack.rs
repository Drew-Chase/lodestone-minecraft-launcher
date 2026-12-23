//! `.mrpack` parsing — Modrinth's modpack format
//! (https://docs.modrinth.com/docs/modpacks/format_definition/).

use std::path::Path;

use serde::Deserialize;

use super::combined_forge;
use crate::error::PlatformError;
use crate::meta::{Modpack, ModpackFile};
use crate::paths::is_contained;

/// The folder of the archive a pack's own files are in. The format fixes its name, so packs do not write it in their index.
const OVERRIDES: &str = "overrides";
/// The folder whose files go over the ones in [`OVERRIDES`], on a client only.
const CLIENT_OVERRIDES: &str = "client-overrides";

/// Whether `url` is an HTTPS address.
fn is_https(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| url.scheme() == "https" && url.host().is_some())
}

/// The `modrinth.index.json` manifest.
#[derive(Debug, Deserialize)]
struct MrpackIndex {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "versionId", default)]
    version_id: Option<String>,
    #[serde(default)]
    dependencies: MrpackDependencies,
    #[serde(default)]
    files: Vec<MrpackFile>,
    #[serde(default)]
    overrides: Option<String>,
}

/// Loader + Minecraft versions the modpack targets. The dependency keys use
/// hyphens (`fabric-loader`, `quilt-loader`) per the mrpack spec.
#[derive(Debug, Default, Deserialize)]
struct MrpackDependencies {
    #[serde(default)]
    minecraft: Option<String>,
    #[serde(rename = "fabric-loader", default)]
    fabric_loader: Option<String>,
    #[serde(default)]
    forge: Option<String>,
    #[serde(rename = "quilt-loader", default)]
    quilt_loader: Option<String>,
    #[serde(default)]
    neoforge: Option<String>,
}

impl MrpackDependencies {
    /// The loader name and version, derived from which dependency key is set. A Forge version takes the Minecraft
    /// version in front, as the loader's own versions name it.
    fn loader(&self) -> (Option<&'static str>, Option<String>) {
        if let Some(version) = &self.fabric_loader {
            (Some("fabric"), Some(version.clone()))
        } else if let Some(version) = &self.forge {
            let minecraft = self.minecraft.as_deref().unwrap_or_default();
            (Some("forge"), Some(combined_forge(minecraft, version)))
        } else if let Some(version) = &self.quilt_loader {
            (Some("quilt"), Some(version.clone()))
        } else if let Some(version) = &self.neoforge {
            (Some("neoforge"), Some(version.clone()))
        } else {
            (None, None)
        }
    }
}

/// One file the modpack installs: a direct download plus its destination path.
#[derive(Debug, Deserialize)]
struct MrpackFile {
    path: String,
    /// The `hashes` map carries `sha1` and `sha512`.
    #[serde(rename = "hashes", default)]
    hash: Option<MrpackHashes>,
    /// Mirrored download urls; the first is used.
    downloads: Vec<String>,
    /// Where the file is wanted. A file with no environment is wanted everywhere.
    #[serde(default)]
    env: Option<MrpackEnv>,
    #[serde(rename = "fileSize", default)]
    file_size: Option<u64>,
}

/// The sides a file is for, each `required`, `optional` or `unsupported`.
#[derive(Debug, Deserialize)]
struct MrpackEnv {
    #[serde(default)]
    client: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MrpackHashes {
    #[serde(default)]
    sha1: Option<String>,
}

pub(super) fn parse(raw: &str, archive: &Path) -> Result<Modpack, PlatformError> {
    let index: MrpackIndex = serde_json::from_str(raw).map_err(|source| PlatformError::ModpackParse {
        path: archive.to_path_buf(),
        source: Box::new(source),
    })?;

    let (loader, loader_version) = index.dependencies.loader();
    let mut files = Vec::with_capacity(index.files.len());
    for file in index.files {
        // The index is written by whoever made the pack, so a path that leaves the instance fails the whole pack.
        if !is_contained(&file.path) {
            return Err(PlatformError::UnsafePath { path: file.path });
        }
        // A file the pack marks as unsupported on the client is for its server, and can stop the game from starting.
        if file.env.as_ref().and_then(|env| env.client.as_deref()) == Some("unsupported") {
            continue;
        }
        // Mirrors are optional; a file without any url cannot be installed. Only HTTPS mirrors are used, as the format asks.
        let Some(first) = file.downloads.first().cloned() else {
            continue;
        };
        let Some(url) = file.downloads.into_iter().find(|url| is_https(url)) else {
            return Err(PlatformError::InsecureUrl { url: first });
        };
        files.push(ModpackFile {
            path: file.path,
            url,
            sha1: file.hash.and_then(|hash| hash.sha1),
            size: file.file_size,
            project_id: None,
            file_id: None,
        });
    }

    Ok(Modpack {
        name: index.name.unwrap_or_else(|| "Modrinth modpack".to_string()),
        version: index.version_id,
        minecraft: index.dependencies.minecraft.unwrap_or_default(),
        loader,
        loader_version,
        files,
        overrides: Some(index.overrides.unwrap_or_else(|| OVERRIDES.to_string())),
        client_overrides: Some(CLIENT_OVERRIDES.to_string()),
        overrides_skip: Vec::new(),
        archives: Vec::new(),
        skipped: Vec::new(),
    })
}

#[cfg(test)]
#[path = "../../tests/modpack/mrpack.rs"]
mod tests;
