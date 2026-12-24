//! Builds for the target that are listed only for an earlier version of the same line. An author rarely goes back to tick 26.4.1 on a
//! build made for 26.4, although the jar says it runs on both. The nearest earlier version with a build is looked at, and the build
//! counts only when the jar's own Minecraft range covers the target.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lodestone_loaders::{Fabric, Loader as ModLoader};
use lodestone_net::download::{self, Target};
use lodestone_platforms::Channel;
use tracing::{debug, warn};

use super::plan::{Answers, Found, Group, ModrinthAnswers, Release, classify};
use super::range::covers;
use super::scan::{LOOKUPS, ask_curseforge};
use crate::app::discover::MODRINTH;
use crate::app::install::new_id;
use crate::app::pages::discover::Source;
use crate::app::paths;

/// The versions of `minecraft`'s line before it, nearest first: 26.4.2 gives 26.4.1 and 26.4. A snapshot has none.
pub(super) fn earlier(minecraft: &str) -> Vec<String> {
    let numbers: Option<Vec<u32>> = minecraft.split('.').map(|part| part.parse().ok()).collect();
    let Some([major, minor, patch]) = numbers.as_deref() else {
        return Vec::new();
    };
    (0..*patch)
        .rev()
        .map(|patch| match patch {
            0 => format!("{major}.{minor}"),
            patch => format!("{major}.{minor}.{patch}"),
        })
        .collect()
}

/// Gives each mod with no release for `minecraft` the nearest earlier build of its project that says it runs on it. `hashes` holds each
/// jar's SHA-1 by file name. A platform that cannot be asked leaves the mods as they are.
pub(super) async fn offer(mods: &mut [Found], hashes: &HashMap<String, String>, loaders: &[String], minecraft: &str) {
    let mut offers: HashMap<String, Option<Release>> = HashMap::new();
    for version in earlier(minecraft) {
        let open: Vec<&Found> = mods
            .iter()
            .filter(|found| found.file.enabled && found.update.is_none() && matches!(found.group, Group::Blocked | Group::Declares))
            .filter(|found| !offers.contains_key(&found.file.file_name))
            .collect();
        if open.is_empty() {
            break;
        }
        let asked: Vec<String> = open.iter().filter_map(|found| hashes.get(&found.file.file_name)).cloned().collect();
        let projects: Vec<String> = open
            .iter()
            .filter_map(|found| found.record.as_ref())
            .filter(|record| record.platform == Source::CurseForge.key())
            .map(|record| record.project_id.clone())
            .collect();
        let versions = [version.clone()];
        let (latest, curseforge) = tokio::join!(
            MODRINTH.latest_by_hashes(&asked, loaders, &versions),
            ask_curseforge(&projects, loaders, &version)
        );
        let modrinth = latest
            .inspect_err(|error| warn!("looking up builds for {version} on Modrinth failed: {error}"))
            .ok()
            .map(|latest| ModrinthAnswers {
                known: HashMap::new(),
                latest,
            });
        let answers = Answers { modrinth, curseforge };
        for found in open {
            let sha1 = hashes.get(&found.file.file_name).map(String::as_str);
            let answer = classify(found.file.clone(), found.record.clone(), sha1, &answers, &version);
            // A jar that already is the nearest build has nothing nearer to move onto.
            if answer.group == Group::Ready {
                let offer = answer.update.filter(|release| is_worth_taking(&found.group, release.version.channel));
                offers.insert(found.file.file_name.clone(), offer);
            }
        }
    }
    let offers: Vec<(String, Release)> = offers.into_iter().filter_map(|(file, release)| Some((file, release?))).collect();
    for batch in offers.chunks(LOOKUPS) {
        let mut tasks = tokio::task::JoinSet::new();
        for (file, release) in batch.iter().cloned() {
            let minecraft = minecraft.to_string();
            tasks.spawn(async move { runs_on(&release, &minecraft).await.then_some((file, release)) });
        }
        while let Some(joined) = tasks.join_next().await {
            let Ok(Some((file, release))) = joined else { continue };
            if let Some(found) = mods.iter_mut().find(|found| found.file.file_name == file) {
                found.group = Group::Declares;
                found.update = Some(release);
            }
        }
    }
}

/// Whether a mod in `group` moves onto a build of `channel`. One whose installed jar already runs on the target does not take a test build.
fn is_worth_taking(group: &Group, channel: Option<Channel>) -> bool {
    *group != Group::Declares || matches!(channel, None | Some(Channel::Release))
}

/// Whether the release's jar says it runs on `minecraft`. The jar is downloaded to be read, and one that cannot be is taken not to.
pub(super) async fn runs_on(release: &Release, minecraft: &str) -> bool {
    let Some(folder) = Scratch::new() else { return false };
    let jar = folder.0.join("mod.jar");
    let target = Target {
        sha1: release.file.sha1.clone(),
        size: release.file.size,
        ..Target::unchecked(release.file.url.clone(), jar.clone())
    };
    let made = tokio::fs::create_dir_all(&folder.0).await;
    if let Err(error) = made {
        warn!("could not make {}: {error}", folder.0.display());
        return false;
    }
    if let Err(error) = download::fetch(&lodestone_net::client(), &target, |_, _| {}).await {
        warn!("could not read what {} runs on: {error}", release.file.name);
        return false;
    }
    let minecraft = minecraft.to_string();
    let covered = tokio::task::spawn_blocking(move || declares(&jar, &minecraft)).await.unwrap_or(false);
    debug!("{} says it runs on the target: {covered}", release.file.name);
    covered
}

/// Whether the jar declares a Minecraft range that covers `minecraft`.
fn declares(jar: &Path, minecraft: &str) -> bool {
    let Ok(info) = ModLoader::<Fabric>::new().extract_mod_info(jar) else {
        return false;
    };
    info.dependencies
        .iter()
        .find(|dependency| dependency.id == "minecraft")
        .and_then(|dependency| covers(dependency.version_range.as_deref()?, minecraft))
        == Some(true)
}

/// A folder in the launcher's cache that is removed when it is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Option<Self> {
        Some(Self(paths::cache_dir()?.join("migrate").join(new_id())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/install/migrate/nearby.rs"]
mod tests;
