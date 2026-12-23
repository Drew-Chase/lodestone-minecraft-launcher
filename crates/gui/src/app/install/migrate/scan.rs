//! Looks up every jar of an instance for the version it would move to. The jars are read and hashed on the blocking pool, and each
//! platform is asked in bulk, so a large instance costs a handful of requests. Only a dependency the instance does not have yet is
//! looked up by itself.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use lodestone_platforms::{ContentType, ContentVersion};
use tracing::warn;

use super::plan::{Answers, CurseForgeAnswers, Found, Group, ModrinthAnswers, Reason, Release, Scan, classify, release_of, requirements};
use crate::app::database::Database;
use crate::app::discover::{MODRINTH, curseforge, details_of, versions_of};
use crate::app::install::game::Game;
use crate::app::mod_sources::{hash_in_background, is_project};
use crate::app::pages::discover::Source;
use crate::app::pages::instance::files::mods::{self as jar_files, ModFile};
use crate::app::pages::library::instance::Loader;
use crate::app::shared_library::{JarHash, ModSource};

/// How many dependencies are looked up at once.
const LOOKUPS: usize = 6;

/// The loaders whose releases run on `loader`, the instance's own first. Quilt also runs Fabric's.
pub(crate) fn accepted_loaders(loader: Loader) -> Vec<String> {
    match loader {
        Loader::Vanilla => Vec::new(),
        Loader::Quilt => vec![Loader::Quilt.to_db().to_string(), Loader::Fabric.to_db().to_string()],
        loader => vec![loader.to_db().to_string()],
    }
}

/// Scans the instance `id`, whose jars are in `mods`, for the game `target`. A vanilla instance runs no mods, so its scan is empty.
pub(crate) async fn scan(db: Database, id: String, mods: PathBuf, target: Game) -> Result<Scan, String> {
    let loaders = accepted_loaders(target.loader);
    if loaders.is_empty() {
        return Ok(Scan::default());
    }
    let minecraft = target.minecraft_version;
    let folder = mods.clone();
    let files: Vec<ModFile> = tokio::task::spawn_blocking(move || jar_files::scan(&folder))
        .await
        .map_err(|error| error.to_string())?;
    if files.is_empty() {
        return Ok(Scan::default());
    }
    let mut records: HashMap<String, ModSource> = by_name(db.mod_sources_of(&id).await?, |record| &record.file_name);
    let cached: HashMap<String, JarHash> = by_name(db.jar_hashes(&id).await?, |hash| &hash.file_name);
    let names: Vec<String> = files.iter().map(|file| file.file_name.clone()).collect();
    let (hashed, _) = hash_in_background(mods, names, cached).await?;
    let hashes: HashMap<String, String> = hashed.into_iter().collect();

    let projects: Vec<String> = records
        .values()
        .filter(|record| record.platform == Source::CurseForge.key())
        .map(|record| record.project_id.clone())
        .collect::<HashSet<String>>()
        .into_iter()
        .collect();
    let all: Vec<String> = hashes.values().cloned().collect();
    let (modrinth, curseforge) = tokio::join!(ask_modrinth(&all, &loaders, &minecraft), ask_curseforge(&projects, &loaders, &minecraft));
    let answers = Answers { modrinth, curseforge };
    let mut scan = Scan {
        mods: files
            .into_iter()
            .map(|file| {
                let record = records.remove(&file.file_name);
                let sha1 = hashes.get(&file.file_name).map(String::as_str);
                classify(file, record, sha1, &answers, &minecraft)
            })
            .collect(),
        dependencies: Vec::new(),
    };
    resolve_dependencies(&mut scan, &loaders, &minecraft).await;
    Ok(scan)
}

fn by_name<T>(items: Vec<T>, name: impl Fn(&T) -> &String) -> HashMap<String, T> {
    items.into_iter().map(|item| (name(&item).clone(), item)).collect()
}

/// The release each hash is, and the newest for the target. `None` when Modrinth could not be asked, which is logged.
async fn ask_modrinth(hashes: &[String], loaders: &[String], minecraft: &str) -> Option<ModrinthAnswers> {
    let versions = [minecraft.to_string()];
    match tokio::try_join!(MODRINTH.versions_by_hashes(hashes), MODRINTH.latest_by_hashes(hashes, loaders, &versions)) {
        Ok((known, latest)) => Some(ModrinthAnswers { known, latest }),
        Err(error) => {
            warn!("looking up {} mods on Modrinth failed: {error}", hashes.len());
            None
        }
    }
}

/// The newest release of each project for the target. The instance's own loader is asked first, and a project with nothing for it is
/// asked again for the other loader the instance runs.
async fn ask_curseforge(projects: &[String], loaders: &[String], minecraft: &str) -> CurseForgeAnswers {
    if projects.is_empty() {
        return CurseForgeAnswers::Answered(HashMap::new());
    }
    let Ok(platform) = curseforge() else {
        return CurseForgeAnswers::NoKey;
    };
    let mut found: HashMap<String, Option<ContentVersion>> = HashMap::new();
    for loader in loaders {
        let asked: Vec<String> = projects
            .iter()
            .filter(|project| !matches!(found.get(*project), Some(Some(_))))
            .cloned()
            .collect();
        if asked.is_empty() {
            break;
        }
        match platform.latest_files(&asked, minecraft, loader).await {
            Ok(latest) => {
                for (project, releases) in latest {
                    found.insert(project, releases.into_iter().find(|release| fits_any(release, loaders, minecraft)));
                }
            }
            Err(error) => {
                warn!("looking up {} mods on CurseForge failed: {error}", asked.len());
                return CurseForgeAnswers::Failed;
            }
        }
    }
    CurseForgeAnswers::Answered(found)
}

fn fits_any(release: &ContentVersion, loaders: &[String], minecraft: &str) -> bool {
    release.loaders.iter().any(|loader| loaders.contains(loader)) && release.minecraft_versions.iter().any(|version| version == minecraft)
}

/// The answer to one dependency's look-up: its release, or its name when it has none for the target, or `None` when it could not be
/// looked up.
type Lookup = Option<Result<Release, String>>;

/// Records `project` as the installed mod it is (see [`is_project`]). Answers whether an installed mod was found.
fn claim(mods: &mut [Found], project: &(Source, String), name: &str, slug: Option<&str>) -> bool {
    let held = mods.iter_mut().find(|found| is_project(&found.file, found.record.as_ref(), name, slug));
    match held {
        Some(found) => {
            found.projects.push(project.clone());
            true
        }
        None => false,
    }
}

/// Looks up the projects the new releases require and the instance does not have, and theirs in turn. A mod whose requirement has no
/// release, or could not be looked up, goes to the user.
async fn resolve_dependencies(scan: &mut Scan, loaders: &[String], minecraft: &str) {
    let mut installed: HashSet<(Source, String)> = scan.mods.iter().flat_map(|found| found.projects.iter().cloned()).collect();
    let mut answers: HashMap<(Source, String), Lookup> = HashMap::new();
    let mut wanted: Vec<(Source, String)> = scan
        .mods
        .iter()
        .filter(|found| found.file.enabled)
        .filter_map(|found| found.update.as_ref())
        .flat_map(requirements)
        .collect();
    loop {
        let mut asked = HashSet::new();
        wanted.retain(|project| !installed.contains(project) && !answers.contains_key(project) && asked.insert(project.clone()));
        if wanted.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for batch in wanted.chunks(LOOKUPS) {
            let mut tasks = tokio::task::JoinSet::new();
            for (source, project) in batch.iter().cloned() {
                let (loaders, minecraft) = (loaders.to_vec(), minecraft.to_string());
                tasks.spawn(async move {
                    let answer = look_up(source, &project, &loaders, &minecraft).await;
                    ((source, project), answer)
                });
            }
            while let Some(joined) = tasks.join_next().await {
                let Ok((project, (name, slug, answer))) = joined else { continue };
                if claim(&mut scan.mods, &project, &name, slug.as_deref()) {
                    installed.insert(project);
                    continue;
                }
                if let Some(Ok(release)) = &answer {
                    next.extend(requirements(release));
                }
                answers.insert(project, answer);
            }
        }
        // A look-up whose task was lost counts as failed, so the loop always ends.
        for project in wanted.into_iter().filter(|project| !installed.contains(project)) {
            answers.entry(project).or_insert(None);
        }
        wanted = next;
    }
    for found in scan.mods.iter_mut().filter(|found| found.file.enabled) {
        if let Some(reason) = found.update.as_ref().and_then(|release| unmet(release, &answers)) {
            found.group = Group::Undecided(reason);
        }
    }
    scan.dependencies = answers.into_values().flatten().flatten().collect();
    scan.dependencies.sort_by_key(|dependency| dependency.name.to_lowercase());
}

/// Why the requirements of `release`, followed to their end, cannot be met. `None` when they can.
fn unmet(release: &Release, answers: &HashMap<(Source, String), Lookup>) -> Option<Reason> {
    let mut seen = HashSet::new();
    let mut queue = requirements(release);
    while let Some(project) = queue.pop() {
        if !seen.insert(project.clone()) {
            continue;
        }
        // A project with no answer is one the instance already has.
        match answers.get(&project) {
            Some(None) => return Some(Reason::LookupFailed),
            Some(Some(Err(name))) => return Some(Reason::MissingDependency(name.clone())),
            Some(Some(Ok(dependency))) => queue.extend(requirements(dependency)),
            None => {}
        }
    }
    None
}

/// Looks a project up, for its name, its slug and its release for the target.
async fn look_up(source: Source, project: &str, loaders: &[String], minecraft: &str) -> (String, Option<String>, Lookup) {
    let (releases, details) = tokio::join!(
        versions_of(source, ContentType::Mod, project),
        details_of(source, ContentType::Mod, project)
    );
    let (name, slug) = details.map_or_else(|_| (project.to_string(), None), |details| (details.name, details.slug));
    let answer = match releases {
        Ok(releases) => Some(
            releases
                .into_iter()
                .find(|release| fits_any(release, loaders, minecraft))
                .and_then(|version| release_of(source, project.to_string(), name.clone(), version))
                .ok_or_else(|| name.clone()),
        ),
        Err(error) => {
            warn!("looking up the dependency {project} failed: {error}");
            None
        }
    };
    (name, slug, answer)
}

#[cfg(test)]
#[path = "../../../../tests/app/install/migrate/scan.rs"]
mod tests;
