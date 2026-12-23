//! Solder, the server a Technic pack's builds live on. A build's manifest lists its mods, and each mod is a zip that unpacks
//! over the instance: `mods/x.jar`, `config/…`, and in one of them the loader's own jar as `bin/modpack.jar`. Most builds
//! name no Forge version in the manifest, so the loader is read from that jar, as Technic's launcher does.

use std::io::Cursor;
use std::path::PathBuf;

use futures_util::future::join_all;
use reqwest::StatusCode;
use reqwest::header::RANGE;
use serde::Deserialize;
use tracing::debug;

use crate::error::PlatformError;
use crate::meta::{ContentType, ContentVersion, Modpack, ModpackArchive};
use crate::modpack::combined_forge;
use crate::modpack::technic::{DESCRIPTORS, Described, describe_zip};
use crate::technic::file_name;

/// How much of the end of a mod's zip is asked for to see what it holds. A zip lists its entries at its end, about a hundred
/// bytes an entry.
const TAIL_BYTES: u64 = 256 * 1024;
/// The largest zip read whole to see what it holds, from a server that does not answer with the end alone.
const WHOLE_LIMIT: u64 = 16 * 1024 * 1024;
/// The largest zip read into memory for the loader's jar inside it.
const DESCRIPTOR_ZIP_LIMIT: u64 = 256 * 1024 * 1024;
/// How many zips are asked about at once.
const PEEKS_AT_ONCE: usize = 16;

/// The names of the mods that hold a pack's loader, as packs name them: Tekkit's `basemods`, Tekkit 2's `forge`.
const LOADER_NAMES: [&str; 9] = [
    "basemods",
    "forge",
    "minecraftforge",
    "neoforge",
    "fabric",
    "fabric-loader",
    "quilt",
    "modpack",
    "core",
];
/// The words in a mod's name that hint it holds the loader: `the-1.12.2-pack-core`.
const LOADER_HINTS: [&str; 7] = ["core", "base", "forge", "modpack", "loader", "fabric", "quilt"];

/// A Solder server's view of a pack: its builds, and the two it singles out.
#[derive(Debug, Deserialize)]
pub(crate) struct SolderPack {
    #[serde(default)]
    builds: Vec<String>,
    /// The build the pack's author recommends, which Technic's launcher installs.
    #[serde(default)]
    recommended: Option<String>,
    /// The newest build.
    #[serde(default)]
    latest: Option<String>,
}

/// A Solder build's manifest: its Minecraft version, its Forge version when it names one, and its mods.
#[derive(Debug, Deserialize)]
pub(crate) struct SolderManifest {
    #[serde(default)]
    minecraft: Option<String>,
    #[serde(default)]
    forge: Option<String>,
    #[serde(default)]
    mods: Vec<SolderMod>,
}

/// One mod of a Solder build: a zip, served from its own url.
#[derive(Debug, Deserialize)]
struct SolderMod {
    #[serde(default)]
    name: Option<String>,
    url: String,
}

/// One version per Solder build. The recommended build is first, since it is the one an install takes, then the newest, then
/// the others from the end of the list, where Solder puts the later ones.
pub(crate) fn versions(id: &str, minecraft: Option<&str>, pack: SolderPack) -> Vec<ContentVersion> {
    let minecraft_versions: Vec<String> = minecraft.map(str::to_string).into_iter().collect();
    let singled_out = [pack.recommended, pack.latest]
        .into_iter()
        .flatten()
        .filter(|build| !build.trim().is_empty());
    let mut builds: Vec<String> = Vec::with_capacity(pack.builds.len() + 2);
    for build in singled_out.chain(pack.builds.into_iter().rev()) {
        if !builds.contains(&build) {
            builds.push(build);
        }
    }
    builds
        .into_iter()
        .map(|build| ContentVersion {
            id: build.clone(),
            project_id: Some(id.to_string()),
            name: Some(build.clone()),
            version_number: build,
            content_type: ContentType::Modpack,
            minecraft_versions: minecraft_versions.clone(),
            loaders: Vec::new(),
            downloads: 0,
            date: None,
            changelog_url: None,
            files: Vec::new(),
            changelog: None,
            channel: None,
            dependencies: Vec::new(),
        })
        .collect()
}

/// The installable modpack of a Solder build. When the manifest names no Forge version, the loader is read from the mod
/// zip that holds it, which is found by asking each zip what it lists.
pub(crate) async fn modpack(
    http: &reqwest::Client,
    name: String,
    fallback_minecraft: Option<String>,
    version: &ContentVersion,
    manifest: SolderManifest,
) -> Result<Modpack, PlatformError> {
    let described = match named_forge(&manifest) {
        Some(_) => None,
        None => find_descriptor(http, &manifest.mods).await?,
    };
    Ok(modpack_from(name, fallback_minecraft, version, manifest, described))
}

/// The Forge version a manifest names, when it names one.
fn named_forge(manifest: &SolderManifest) -> Option<&str> {
    manifest.forge.as_deref().map(str::trim).filter(|forge| !forge.is_empty())
}

/// The installable modpack of a Solder build, from its manifest and what the loader's descriptor named. Each mod is an
/// archive laid over the instance. The manifest's Forge version wins over the descriptor's, and its Minecraft version over
/// the descriptor's and the pack's. A build with neither a Forge version nor a descriptor is vanilla, as it is in Technic's
/// launcher.
fn modpack_from(
    name: String,
    fallback_minecraft: Option<String>,
    version: &ContentVersion,
    manifest: SolderManifest,
    described: Option<Described>,
) -> Modpack {
    let described = described.unwrap_or_default();
    let named = named_forge(&manifest).map(str::to_string);
    let minecraft = manifest
        .minecraft
        .filter(|minecraft| !minecraft.trim().is_empty())
        .or(described.minecraft)
        .or(fallback_minecraft)
        .unwrap_or_default();
    let (loader, loader_version) = match named {
        Some(forge) => (Some("forge"), Some(combined_forge(&minecraft, &forge))),
        None => (described.loader, described.loader_version),
    };
    let archives = manifest
        .mods
        .into_iter()
        .map(|mod_| {
            let file = file_name(&mod_.url);
            ModpackArchive {
                name: if file.is_empty() { mod_.name.unwrap_or_default() } else { file },
                url: mod_.url,
                // Solder names an MD5 and a size for each zip. The size is not checked: it is entered when the zip is
                // added to the server, and a zip replaced since then would fail an install that Technic's launcher runs.
                sha1: None,
                size: None,
                target: String::new(),
                prefix: String::new(),
            }
        })
        .collect();
    Modpack {
        name,
        version: Some(version.version_number.clone()),
        minecraft,
        loader,
        loader_version,
        files: Vec::new(),
        overrides: None,
        client_overrides: None,
        // The loader is installed by the launcher, so its jar and profile are not unpacked.
        overrides_skip: DESCRIPTORS.iter().map(|name| name.to_string()).collect(),
        archives,
        skipped: Vec::new(),
    }
}

/// The order the mods are asked in for the loader's descriptor: the ones named like the mod that holds it, then the ones
/// whose name hints at it, then the rest. Each group keeps the manifest's order.
fn probe_order(mods: &[SolderMod]) -> Vec<usize> {
    let rank = |mod_: &SolderMod| {
        let name = mod_.name.as_deref().unwrap_or_default().to_ascii_lowercase();
        if LOADER_NAMES.contains(&name.as_str()) {
            0
        } else if LOADER_HINTS.iter().any(|hint| name.contains(hint)) {
            1
        } else {
            2
        }
    };
    let mut order: Vec<usize> = (0..mods.len()).collect();
    order.sort_by_key(|&index| rank(&mods[index]));
    order
}

/// What the loader's descriptor names, from the first mod zip that holds one. `None` when no zip does. A zip is asked only
/// for its end, where it lists its entries, and only a zip that lists a descriptor is read whole.
async fn find_descriptor(http: &reqwest::Client, mods: &[SolderMod]) -> Result<Option<Described>, PlatformError> {
    let order = probe_order(mods);
    let mut failed = None;
    for chunk in order.chunks(PEEKS_AT_ONCE) {
        let mut peeks = Vec::with_capacity(chunk.len());
        for &index in chunk {
            peeks.push(lists_descriptor(http, &mods[index].url));
        }
        for (&index, listed) in chunk.iter().zip(join_all(peeks).await) {
            match listed {
                Ok(true) => {
                    if let Some(described) = read_descriptor(http, &mods[index].url).await? {
                        return Ok(Some(described));
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    debug!("could not see what {} holds: {error}", mods[index].url);
                    failed.get_or_insert(error);
                }
            }
        }
    }
    // A zip that could not be asked may be the one that holds the loader, so the pack is not taken for vanilla.
    match failed {
        Some(error) => Err(error),
        None => Ok(None),
    }
}

/// Whether the zip at `url` lists a loader descriptor among its entries, from the end of the zip alone.
async fn lists_descriptor(http: &reqwest::Client, url: &str) -> Result<bool, PlatformError> {
    let network = |source| PlatformError::Network {
        url: url.to_string(),
        source,
    };
    let response = http
        .get(url)
        .header(RANGE, format!("bytes=-{TAIL_BYTES}"))
        .send()
        .await
        .map_err(network)?;
    let status = response.status();
    if !status.is_success() {
        // The install fetches this zip again and reports what is wrong with it. Here it only holds no descriptor.
        return Ok(false);
    }
    // A server that ignores the range answers with the whole zip, which is read only when it is small.
    let whole = status != StatusCode::PARTIAL_CONTENT;
    if whole && response.content_length().is_none_or(|length| length > WHOLE_LIMIT) {
        return Ok(false);
    }
    let bytes = response.bytes().await.map_err(network)?;
    Ok(names_descriptor(&bytes))
}

/// Whether `bytes`, the end of a zip, name a loader descriptor. A zip writes each entry's path as plain bytes in the list
/// at its end.
fn names_descriptor(bytes: &[u8]) -> bool {
    DESCRIPTORS
        .iter()
        .any(|name| bytes.windows(name.len()).any(|window| window == name.as_bytes()))
}

/// What the descriptor in the zip at `url` names, with the zip read whole. `None` when it holds none after all.
async fn read_descriptor(http: &reqwest::Client, url: &str) -> Result<Option<Described>, PlatformError> {
    let network = |source| PlatformError::Network {
        url: url.to_string(),
        source,
    };
    let response = http.get(url).send().await.map_err(network)?;
    let status = response.status();
    if !status.is_success() {
        return Err(PlatformError::UnexpectedResponse {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    let named = PathBuf::from(file_name(url));
    if response.content_length().is_some_and(|length| length > DESCRIPTOR_ZIP_LIMIT) {
        return Err(PlatformError::ModpackParse {
            path: named,
            source: format!("the zip that holds the loader is larger than {DESCRIPTOR_ZIP_LIMIT} bytes").into(),
        });
    }
    let bytes = response.bytes().await.map_err(network)?;
    // Unpacking the loader's jar is work for the blocking pool, not for the thread the requests run on.
    let path = named.clone();
    let read = tokio::task::spawn_blocking(move || describe_zip(Cursor::new(bytes), &path)).await;
    read.unwrap_or_else(|error| {
        Err(PlatformError::ModpackParse {
            path: named,
            source: Box::new(error),
        })
    })
}

#[cfg(test)]
#[path = "../tests/solder.rs"]
mod tests;
