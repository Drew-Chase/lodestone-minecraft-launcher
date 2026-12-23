//! Reading a platform's modpack into the install that makes its instance. Each platform gives a pack its own way: Modrinth
//! and CurseForge as one archive, FTB and ATLauncher as a list of files, and Technic as a Solder build or a zip of the whole
//! instance. The Discover page, the setup wizard, the Import dialog and the in-place pack update all read packs through here.

use std::path::{Path, PathBuf};

use lodestone_platforms::{ContentType, ContentVersion, Modpack, ModpackFile, SkipReason, SkippedFile};
use tracing::warn;

use super::{ATLAUNCHER, FTB, MODRINTH, TECHNIC, chosen_release, curseforge, download_folder, download_version, versions_of};
use crate::app::install::InstallRequest;
use crate::app::install::pack::{self, Page};
use crate::app::lang;
use crate::app::pages::discover::{Project, Source};
use crate::app::paths::LauncherPaths;
use crate::app::shared_library;

/// How many CurseForge file links are resolved at once when a modpack installs.
const RESOLVE_AT_ONCE: usize = 8;

/// Reads a modpack, downloading its archive into the shared folder when it has one, and returns the install that makes its instance,
/// with the archive's size (zero when it has no archive).
pub(crate) async fn prepare_modpack(project: Project, paths: LauncherPaths, taken: Vec<String>) -> Result<(InstallRequest, u64), String> {
    let versions = versions_of(project.source, project.content, &project.project_id).await?;
    let version = chosen_release(versions, &project).ok_or_else(|| lang::t("discover.no_version").to_string())?;
    let folder = download_folder(&project, &version);
    let shared = shared_library::folder(&paths, ContentType::Modpack).join(&folder);
    let (modpack, archive) = pack_of_release(project.source, &project.name, &version, &shared).await?;
    // The archive's size is what an import from the page lists, so it is read before the archive is taken.
    let bytes = archive
        .as_deref()
        .and_then(|path| std::fs::metadata(path).ok())
        .map_or(0, |meta| meta.len());
    let source = Some(project.source);
    let page = Page {
        source: project.source,
        project_id: project.project_id,
        url: project.web_url,
        icon_url: project.icon_url,
    };
    let release = pack::Release {
        id: version.id.clone(),
        number: version.version_number.clone(),
    };
    let request = pack::request(&paths, &taken, modpack, archive, source, Some(page), Some(release)).await?;
    Ok((request, bytes))
}

/// The modpack a release of a platform project is, read the way its platform gives it, with the archive it came in when it has
/// one. `shared` is the release's folder in the shared downloads, where its archive is kept. `name` is the project's name, which
/// a zip pack takes for its own.
pub(crate) async fn pack_of_release(
    source: Source,
    name: &str,
    version: &ContentVersion,
    shared: &Path,
) -> Result<(Modpack, Option<PathBuf>), String> {
    match source {
        Source::Modrinth => {
            let archive = pack_archive(download_version(source, version, shared).await?)?;
            let modpack = MODRINTH.parse_modpack(&archive).map_err(|error| error.to_string())?;
            Ok((modpack, Some(archive)))
        }
        Source::CurseForge => {
            let archive = pack_archive(download_version(source, version, shared).await?)?;
            let modpack = curseforge()?.parse_modpack(&archive).map_err(|error| error.to_string())?;
            Ok((modpack, Some(archive)))
        }
        Source::Ftb => {
            let modpack = FTB.modpack(version).await.map_err(|error| error.to_string())?;
            write_manifest(shared, &modpack)?;
            Ok((modpack, None))
        }
        Source::AtLauncher => {
            let modpack = ATLAUNCHER.modpack(version).await.map_err(|error| error.to_string())?;
            Ok((modpack, None))
        }
        // A Solder build names its mods on its server, so nothing is downloaded before the install.
        Source::Technic if version.files.is_empty() => {
            let modpack = TECHNIC.modpack(version).await.map_err(|error| error.to_string())?;
            Ok((modpack, None))
        }
        // A zip pack names its zip as its only file. The zip is read for its loader, then unpacked. Its file
        // name is the version's, and it names no Minecraft version unless it is a Forge pack, so the
        // project's name and the version's Minecraft version stand in for them.
        Source::Technic => {
            let archive = pack_archive(download_version(source, version, shared).await?)?;
            let mut modpack = TECHNIC.parse_modpack(&archive).map_err(|error| error.to_string())?;
            modpack.name = name.to_string();
            if modpack.minecraft.is_empty() {
                modpack.minecraft = version.minecraft_versions.first().cloned().unwrap_or_default();
            }
            Ok((modpack, Some(archive)))
        }
    }
}

/// The archive a modpack downloaded as: its first `.mrpack` or `.zip`, or the first file.
fn pack_archive(files: Vec<PathBuf>) -> Result<PathBuf, String> {
    let is_archive = |path: &PathBuf| matches!(path.extension().and_then(|ext| ext.to_str()), Some("mrpack" | "zip"));
    files
        .iter()
        .find(|path| is_archive(path))
        .or_else(|| files.first())
        .cloned()
        .ok_or_else(|| lang::t("discover.no_version").to_string())
}

/// Keeps an FTB modpack's file list in its shared folder, since FTB packs are not one archive.
fn write_manifest(dir: &Path, modpack: &Modpack) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let files: Vec<serde_json::Value> = modpack
        .files
        .iter()
        .map(|file| serde_json::json!({ "path": file.path, "url": file.url, "sha1": file.sha1, "size": file.size }))
        .collect();
    let manifest = serde_json::json!({
        "name": modpack.name,
        "minecraft": modpack.minecraft,
        "loader": modpack.loader,
        "loader_version": modpack.loader_version,
        "files": files,
    });
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
    lodestone_fs::write_atomic(&dir.join("modpack.json"), &bytes).map_err(|error| error.to_string())
}

/// Resolves the CurseForge files of a modpack to their download urls, a few at a time.
pub(crate) async fn resolve_curseforge_files(files: Vec<ModpackFile>) -> Result<Vec<ModpackFile>, String> {
    let mut resolved = Vec::with_capacity(files.len());
    let mut remaining = files.into_iter();
    loop {
        let batch: Vec<ModpackFile> = remaining.by_ref().take(RESOLVE_AT_ONCE).collect();
        if batch.is_empty() {
            break;
        }
        let mut calls = tokio::task::JoinSet::new();
        for file in batch {
            calls.spawn(resolve_one(file));
        }
        while let Some(joined) = calls.join_next().await {
            resolved.push(joined.map_err(|error| error.to_string())??);
        }
    }
    Ok(resolved)
}

/// Resolves the files a pack names only by their CurseForge ids, as [`resolve_curseforge_files`] does, but leaves out the ones
/// CurseForge gives no link for instead of failing: with no CurseForge key built in, that is all of them. The files left out
/// come back as skipped, so the pack installs and the player is told what is missing. ATLauncher packs name mods their authors
/// keep to CurseForge this way.
pub(crate) async fn resolve_or_skip(files: Vec<ModpackFile>) -> (Vec<ModpackFile>, Vec<SkippedFile>) {
    let (named, mut kept): (Vec<ModpackFile>, Vec<ModpackFile>) = files.into_iter().partition(|file| file.url.is_empty());
    let by_hand = |path: &str| SkippedFile {
        name: path.rsplit('/').next().unwrap_or(path).to_string(),
        reason: SkipReason::ByHand,
        website: None,
    };
    if curseforge().is_err() {
        let skipped = named.iter().map(|file| by_hand(&file.path)).collect();
        return (kept, skipped);
    }
    let mut skipped = Vec::new();
    let mut remaining = named.into_iter();
    loop {
        let batch: Vec<ModpackFile> = remaining.by_ref().take(RESOLVE_AT_ONCE).collect();
        if batch.is_empty() {
            break;
        }
        let mut calls = tokio::task::JoinSet::new();
        for file in batch {
            calls.spawn(async move {
                let path = file.path.clone();
                (resolve_one(file).await, path)
            });
        }
        while let Some(joined) = calls.join_next().await {
            match joined {
                Ok((Ok(file), _)) => kept.push(file),
                Ok((Err(error), path)) => {
                    warn!("CurseForge gave no link for {path}, so it is left out: {error}");
                    skipped.push(by_hand(&path));
                }
                Err(error) => warn!("a CurseForge lookup did not finish: {error}"),
            }
        }
    }
    (kept, skipped)
}

/// The file with its download url, its name and its hash filled in, asked of CurseForge when the modpack named only ids.
/// The file keeps the folder its path names, and a path that names none goes to `mods/`: a CurseForge manifest gives no
/// path, so the jar's own name places it.
async fn resolve_one(mut file: ModpackFile) -> Result<ModpackFile, String> {
    if !file.url.is_empty() {
        return Ok(file);
    }
    let (Some(project), Some(id)) = (file.project_id.as_deref(), file.file_id.as_deref()) else {
        return Err(lang::t_with("discover.install.no_url", &[("file", file.path.as_str())]).to_string());
    };
    let jar = curseforge()?.file(project, id).await.map_err(|error| error.to_string())?;
    file.path = format!("{}/{}", folder_of(&file.path), jar.name);
    file.url = jar.url;
    file.sha1 = jar.sha1;
    file.size = jar.size;
    Ok(file)
}

/// The folder of the instance a file's path names, or `mods` when it names none.
fn folder_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((folder, _)) if !folder.is_empty() => folder,
        _ => "mods",
    }
}

#[cfg(test)]
#[path = "../../../tests/app/discover/packs.rs"]
mod tests;
