//! Technic packs name their loader in a descriptor: `bin/version.json`, or `bin/modpack.jar`, which is the loader's own
//! jar and holds a `version.json` (or, before Minecraft 1.6, only Forge's `forgeversion.properties`). A zip pack is a zip
//! of the whole instance with the descriptor in it, and a Solder pack ships the descriptor inside one of its mod zips. The
//! install unpacks everything except the descriptors.

use std::io::{Cursor, Read, Seek};
use std::path::Path;

use serde::Deserialize;

use super::combined_forge;
use crate::error::PlatformError;
use crate::meta::Modpack;

/// The loader descriptors. The install leaves them out of the unpacked instance.
pub(crate) const DESCRIPTORS: [&str; 2] = ["bin/modpack.jar", "bin/version.json"];

/// The fields of a `version.json` that name the loader.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VersionJson {
    #[serde(default)]
    id: String,
    /// The Minecraft version the loader's profile is laid over.
    #[serde(default)]
    inherits_from: Option<String>,
    #[serde(default)]
    libraries: Vec<Library>,
    #[serde(default)]
    arguments: Option<Arguments>,
}

#[derive(Debug, Deserialize)]
struct Library {
    name: String,
}

/// The arguments of a modern profile. The game's hold the loader's own version behind `--fml.*` flags.
#[derive(Debug, Deserialize)]
struct Arguments {
    #[serde(default)]
    game: Vec<serde_json::Value>,
}

/// What a descriptor names: the loader, its version, and the Minecraft version it targets.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Described {
    pub(crate) loader: Option<&'static str>,
    pub(crate) loader_version: Option<String>,
    pub(crate) minecraft: Option<String>,
}

/// Reads a Technic zip into the modpack it describes. The zip unpacks whole, except for the loader
/// descriptors. The Minecraft version comes from the descriptor when it names one, and is
/// empty otherwise, so the caller supplies it.
pub(crate) fn parse(archive: &Path) -> Result<Modpack, PlatformError> {
    let file = std::fs::File::open(archive).map_err(|source| PlatformError::Io {
        path: archive.to_path_buf(),
        source,
    })?;
    read_pack(file, archive)
}

/// The modpack a Technic zip describes, read from any seekable reader. `archive` names the pack, and
/// the file in errors.
fn read_pack<R: Read + Seek>(reader: R, archive: &Path) -> Result<Modpack, PlatformError> {
    let described = describe_zip(reader, archive)?.unwrap_or_default();
    Ok(Modpack {
        name: archive.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned()),
        version: None,
        minecraft: described.minecraft.unwrap_or_default(),
        loader: described.loader,
        loader_version: described.loader_version,
        files: Vec::new(),
        overrides: Some(String::new()),
        client_overrides: None,
        overrides_skip: DESCRIPTORS.iter().map(|name| name.to_string()).collect(),
        archives: Vec::new(),
        skipped: Vec::new(),
    })
}

/// What the descriptor inside a zip names, or `None` when the zip holds no descriptor. A zip pack holds its own, and a
/// Solder pack holds it in one of its mod zips. `archive` names the zip in errors.
pub(crate) fn describe_zip<R: Read + Seek>(reader: R, archive: &Path) -> Result<Option<Described>, PlatformError> {
    let mut zip = zip::ZipArchive::new(reader).map_err(|error| parse_error(archive, error))?;
    if let Some(bytes) = read_entry(&mut zip, archive, "bin/version.json", super::MAX_MANIFEST_BYTES)? {
        return describe(&bytes, archive).map(Some);
    }
    let Some(jar) = read_entry(&mut zip, archive, "bin/modpack.jar", MAX_JAR_BYTES)? else {
        return Ok(None);
    };
    let mut nested = zip::ZipArchive::new(Cursor::new(jar)).map_err(|error| parse_error(archive, error))?;
    if let Some(bytes) = read_entry(&mut nested, archive, "version.json", super::MAX_MANIFEST_BYTES)? {
        return describe(&bytes, archive).map(Some);
    }
    // Forge before Minecraft 1.6 was patched into the game's jar and wrote no profile. Its jar still names its build.
    let forge = read_entry(&mut nested, archive, "forgeversion.properties", super::MAX_MANIFEST_BYTES)?;
    let fml = read_entry(&mut nested, archive, "fmlversion.properties", super::MAX_MANIFEST_BYTES)?;
    Ok(Some(
        forge.map_or_else(Described::default, |forge| describe_properties(&forge, fml.as_deref())),
    ))
}

/// The largest `bin/modpack.jar` read into memory to find the version inside it.
const MAX_JAR_BYTES: u64 = 256 * 1024 * 1024;

/// One entry's bytes, or `None` when the archive has no such entry. An entry longer than `limit` is refused, whatever its
/// header declares, so a crafted archive cannot fill memory.
fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, archive: &Path, name: &str, limit: u64) -> Result<Option<Vec<u8>>, PlatformError> {
    match zip.by_name(name) {
        Ok(entry) => {
            let mut bytes = Vec::new();
            entry.take(limit + 1).read_to_end(&mut bytes).map_err(|source| PlatformError::Io {
                path: archive.to_path_buf(),
                source,
            })?;
            if bytes.len() as u64 > limit {
                return Err(PlatformError::ModpackParse {
                    path: archive.to_path_buf(),
                    source: format!("{name} is larger than {limit} bytes").into(),
                });
            }
            Ok(Some(bytes))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(parse_error(archive, error)),
    }
}

fn parse_error(archive: &Path, error: zip::result::ZipError) -> PlatformError {
    PlatformError::ModpackParse {
        path: archive.to_path_buf(),
        source: Box::new(error),
    }
}

/// The loader, its version and the Minecraft version a `version.json` names. The libraries decide the
/// loader; a pack with none of the known loader libraries is vanilla.
fn describe(bytes: &[u8], archive: &Path) -> Result<Described, PlatformError> {
    let descriptor: VersionJson = serde_json::from_slice(bytes).map_err(|error| PlatformError::ModpackParse {
        path: archive.to_path_buf(),
        source: Box::new(error),
    })?;
    // A library is `group:artifact:version`, and may add a classifier or a file type: `…:1.21.1-52.1.0:universal`.
    let library = |prefixes: &[&str]| {
        descriptor
            .libraries
            .iter()
            .find_map(|library| prefixes.iter().find_map(|prefix| library.name.strip_prefix(prefix)))
            .map(|version| version.split([':', '@']).next().unwrap_or(version).to_string())
            .filter(|version| !version.is_empty())
    };
    let argument = |flag: &str| {
        let game = &descriptor.arguments.as_ref()?.game;
        let at = game.iter().position(|value| value.as_str() == Some(flag))?;
        game.get(at + 1)?.as_str().map(str::to_string)
    };
    let inherited = descriptor.inherits_from.clone().filter(|minecraft| !minecraft.trim().is_empty());

    // NeoForge's profile lists no library of its own, so its id and its arguments name the build.
    let neoforge = neoforge_in(&descriptor.id)
        .or_else(|| argument("--fml.neoForgeVersion"))
        .or_else(|| library(&["net.neoforged:neoforge:"]));
    if let Some(version) = neoforge {
        return Ok(Described {
            loader: Some("neoforge"),
            loader_version: Some(version),
            minecraft: inherited.or_else(|| argument("--fml.mcVersion")),
        });
    }
    if let Some(version) = library(&[
        "net.minecraftforge:forge:",
        "net.minecraftforge:minecraftforge:",
        "net.minecraftforge:fmlloader:",
    ]) {
        // Forge's version carries its Minecraft version in front, `1.12.2-14.23.5.2847`, except before 1.7, where the
        // library is `minecraftforge:9.11.1.965` and the profile's id, `1.6.4-Forge9.11.1.965`, names the game.
        let minecraft = minecraft_in_front(&version)
            .or(inherited)
            .or_else(|| argument("--fml.mcVersion"))
            .or_else(|| minecraft_in_front(&descriptor.id));
        let loader_version = match minecraft.as_deref() {
            Some(minecraft) => combined_forge(minecraft, &version),
            None => version,
        };
        return Ok(Described {
            loader: Some("forge"),
            loader_version: Some(loader_version),
            minecraft,
        });
    }
    if let Some(version) = library(&["net.fabricmc:fabric-loader:"]) {
        return Ok(Described {
            loader: Some("fabric"),
            loader_version: Some(version),
            minecraft: inherited,
        });
    }
    if let Some(version) = library(&["org.quiltmc:quilt-loader:"]) {
        return Ok(Described {
            loader: Some("quilt"),
            loader_version: Some(version),
            minecraft: inherited,
        });
    }
    Ok(Described {
        minecraft: inherited,
        ..Described::default()
    })
}

/// The NeoForge build a profile's id names: `neoforge-21.1.95`, or `1.20.1-neoforge-47.1.106` for the builds that kept
/// Forge's numbering.
fn neoforge_in(id: &str) -> Option<String> {
    let build = id
        .strip_prefix("neoforge-")
        .or_else(|| id.split_once("-neoforge-").map(|(_, build)| build))?;
    (!build.is_empty()).then(|| build.to_string())
}

/// The Minecraft version in front of a Forge version or a profile id, `1.7.10` of `1.7.10-10.13.4.1614-1.7.10`. `None` when
/// what stands in front of the first dash is not a Minecraft version, or there is no dash.
fn minecraft_in_front(name: &str) -> Option<String> {
    let (front, _) = name.split_once('-')?;
    let is_minecraft = front.starts_with("1.") && front.chars().all(|c| c.is_ascii_digit() || c == '.');
    is_minecraft.then(|| front.to_string())
}

/// The Forge build `forgeversion.properties` names, and the Minecraft version `fmlversion.properties` names beside it. These
/// are all a jar of Forge for Minecraft 1.5.2 and older says about itself.
fn describe_properties(forge: &[u8], fml: Option<&[u8]>) -> Described {
    let forge = String::from_utf8_lossy(forge);
    let part = |name: &str| property(&forge, &format!("forge.{name}.number"));
    let Some(build) = part("major")
        .zip(part("minor"))
        .zip(part("revision"))
        .zip(part("build"))
        .map(|(((major, minor), revision), build)| format!("{major}.{minor}.{revision}.{build}"))
    else {
        return Described::default();
    };
    let minecraft = fml.and_then(|fml| property(&String::from_utf8_lossy(fml), "fmlbuild.mcversion").map(str::to_string));
    let loader_version = match minecraft.as_deref() {
        Some(minecraft) => combined_forge(minecraft, &build),
        None => build,
    };
    Described {
        loader: Some("forge"),
        loader_version: Some(loader_version),
        minecraft,
    }
}

/// The value of `key` in a Java properties text, when it has one.
fn property<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
#[path = "../../tests/modpack/technic.rs"]
mod tests;
