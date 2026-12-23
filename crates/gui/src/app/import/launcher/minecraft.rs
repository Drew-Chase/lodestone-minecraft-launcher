//! The official Minecraft launcher. Its profiles live in `launcher_profiles.json`, or `launcher_profiles_microsoft_store.json`
//! for the Store build. A profile the player made is an instance: its game folder is its `gameDir`, or the `.minecraft` folder
//! when it names none. The built-in latest-release and latest-snapshot profiles are not instances.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::{Instance, Launcher, Meta, forge_version, instance, no_game_folder, no_version, read_json, unrecognised};
use crate::app::pages::library::instance::Loader;

/// The profile files the launcher keeps, the Store build's last.
const PROFILE_FILES: [&str; 2] = ["launcher_profiles.json", "launcher_profiles_microsoft_store.json"];

/// The profile types the launcher creates for itself. They are not instances.
const BUILT_IN: [&str; 2] = ["latest-release", "latest-snapshot"];

/// The parts of a profiles file the import reads.
#[derive(Deserialize)]
struct ProfilesFile {
    #[serde(default)]
    profiles: BTreeMap<String, Profile>,
}

#[derive(Deserialize)]
struct Profile {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(rename = "lastVersionId", default)]
    last_version_id: Option<String>,
    #[serde(rename = "gameDir", default)]
    game_dir: Option<PathBuf>,
}

/// The `.minecraft` folder for `folder`: the folder itself, or its `.minecraft` folder, when it holds a profiles file.
pub(super) fn instances_in(folder: &Path) -> Option<PathBuf> {
    [folder.to_path_buf(), folder.join(".minecraft")]
        .into_iter()
        .find(|dir| profiles_file(dir).is_some())
}

/// The instances in `dir`: each custom profile, with its source as `<folder>#<profile id>`.
pub(super) fn list(launcher: Launcher, dir: &Path) -> Result<Vec<Instance>, String> {
    let Some(path) = profiles_file(dir) else {
        return Ok(Vec::new());
    };
    let file: ProfilesFile = read_json(&path)?;
    Ok(file
        .profiles
        .iter()
        .filter(|(_, profile)| !BUILT_IN.contains(&profile.kind.as_deref().unwrap_or("")))
        .map(|(id, profile)| {
            let name = profile.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| id.clone());
            let source = format!("{}#{id}", dir.to_string_lossy());
            instance(launcher, source, name, read(dir, id))
        })
        .collect())
}

/// Reads the profile `profile_id` from the `.minecraft` folder `folder`.
pub(super) fn read(folder: &Path, profile_id: &str) -> Result<Meta, String> {
    let path = profiles_file(folder).ok_or_else(no_game_folder)?;
    let file: ProfilesFile = read_json(&path)?;
    let profile = file.profiles.get(profile_id).ok_or_else(unrecognised)?;
    let version = profile.last_version_id.as_deref().ok_or_else(no_version)?;
    let (minecraft, loader, loader_version) = parse_version(version)?;
    let game_dir = profile.game_dir.clone().unwrap_or_else(|| folder.to_path_buf());
    if !game_dir.is_dir() {
        return Err(no_game_folder());
    }
    Ok(Meta {
        name: profile
            .name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| profile_id.to_string()),
        minecraft,
        loader,
        loader_version,
        game_dir,
        skip: Vec::new(),
    })
}

/// The profiles file in `dir`, the first of the two the launcher keeps that exists.
fn profiles_file(dir: &Path) -> Option<PathBuf> {
    PROFILE_FILES.iter().map(|name| dir.join(name)).find(|path| path.is_file())
}

/// The Minecraft version, loader and loader version a launch version id names. The ids the launcher holds are a bare
/// version (`1.20.1`, `1.21-pre1`), `fabric-loader-<loader>-<version>`, `quilt-loader-<loader>-<version>`, a Forge id, or
/// `neoforge-<build>`. Forge has written its ids several ways over the years: `1.20.1-forge-47.2.0`, `1.20.3-forge49.0.2`,
/// `1.12.2-forge1.12.2-14.23.5.2847` and `1.7.10-Forge10.13.4.1614-1.7.10`. The first NeoForge wrote `1.20.1-neoforge-47.1.106`.
/// The Minecraft version of any other NeoForge build is the one its own number carries.
fn parse_version(id: &str) -> Result<(String, Loader, Option<String>), String> {
    if let Some(rest) = id.strip_prefix("fabric-loader-") {
        return loader_and_minecraft(rest, Loader::Fabric);
    }
    if let Some(rest) = id.strip_prefix("quilt-loader-") {
        return loader_and_minecraft(rest, Loader::Quilt);
    }
    if let Some(build) = id.strip_prefix("neoforge-") {
        let minecraft = lodestone_loaders::neoforge_minecraft(build).ok_or_else(unrecognised)?;
        return Ok((minecraft, Loader::NeoForge, Some(build.to_string())));
    }
    if let Some((minecraft, build)) = id.split_once("-neoforge-") {
        return named(minecraft, build, Loader::NeoForge);
    }
    // The marker is matched whatever its case, since the oldest ids write `Forge`. ASCII lowering keeps the byte offsets.
    if let Some(at) = id.to_ascii_lowercase().find("-forge") {
        let build = id[at + "-forge".len()..].trim_start_matches('-');
        return named(&id[..at], build, Loader::Forge);
    }
    if id.contains('-') && !is_vanilla_prerelease(id) {
        return Err(unrecognised());
    }
    Ok((id.to_string(), Loader::Vanilla, None))
}

/// The answer for an id that names its Minecraft version and its loader's build apart. A Forge build takes the Minecraft
/// version in front, as the loader's own versions name it.
fn named(minecraft: &str, build: &str, loader: Loader) -> Result<(String, Loader, Option<String>), String> {
    if minecraft.is_empty() || build.is_empty() {
        return Err(unrecognised());
    }
    let version = match loader {
        Loader::Forge => forge_version(minecraft, build),
        _ => build.to_string(),
    };
    Ok((minecraft.to_string(), loader, Some(version)))
}

/// Whether a vanilla id with a dash is one of Mojang's own: a pre-release, a release candidate or a snapshot of the newer
/// naming, such as `1.21-pre1`, `1.21.5-rc2` and `26.1-snapshot-3`. Any other dashed id is some other tool's.
fn is_vanilla_prerelease(id: &str) -> bool {
    let Some((version, tag)) = id.split_once('-') else {
        return false;
    };
    let numbered = |prefix: &str| {
        tag.strip_prefix(prefix)
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()))
    };
    version.starts_with(|first: char| first.is_ascii_digit()) && (numbered("pre") || numbered("rc") || numbered("snapshot-"))
}

/// A fabric or quilt id's `<loader version>-<minecraft version>` part.
fn loader_and_minecraft(rest: &str, loader: Loader) -> Result<(String, Loader, Option<String>), String> {
    let (loader_version, minecraft) = rest.rsplit_once('-').ok_or_else(unrecognised)?;
    if loader_version.is_empty() || minecraft.is_empty() {
        return Err(unrecognised());
    }
    Ok((minecraft.to_string(), loader, Some(loader_version.to_string())))
}

#[cfg(test)]
#[path = "../../../../tests/app/import/launcher/minecraft.rs"]
mod tests;
