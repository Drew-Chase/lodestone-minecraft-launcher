//! Moving an instance to another Minecraft version together with its mods. [`scan`] looks every mod up for the target, [`plan`] turns
//! the choices into changes, and [`migrate`] carries them out.
//!
//! The job fetches everything first: the game, then the new jars into the workspace an in-place pack update uses. The worlds and the
//! mods are kept next, and only then does the instance change, under the update's journal. A stop before the journal leaves the
//! instance as it was, one after it is rolled back, and a crash is settled by the next launch, exactly as a pack update's is.

mod nearby;
pub(crate) mod plan;
pub(crate) mod range;
pub(crate) mod scan;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use lodestone_snapshots::model::Kind as SnapshotKind;
use lodestone_snapshots::store as snapshot_store;
use sipper::Sender as ProgressSender;
use sipper::{Sipper, sipper};

use self::plan::{Changes, Install};
use super::game::{Game, prepare_game, switched};
use super::update::journal::{Journal, Workspace, move_file};
use super::update::{Unwritten, back_up_worlds, fetch_jars, roll_back, settle_committed, workspace_of};
use super::{InstallProgress, Stage, ensure, new_id, report};
use crate::app::database::Database;
use crate::app::lang;
use crate::app::launch::libraries::Item;
use crate::app::pages::instance::files::mods::{self as jar_files, Declared, switched_name};
use crate::app::pages::instance::mods::Row;
use crate::app::pages::library::instance::Instance;
use crate::app::paths::LauncherPaths;
use crate::app::shared_library::{self, ModSource};
use crate::app::snapshot_actions;

/// What a migration takes: the instance as the library holds it, the game it moves onto, and what changes in its `mods/`.
#[derive(Debug, Clone)]
pub struct MigrateRequest {
    pub paths: LauncherPaths,
    pub instance: Instance,
    pub target: Game,
    pub changes: Changes,
    /// The names of the mods the changes switch off, for the notice that reports them.
    pub disabled: Vec<String>,
    /// Whether every world is backed up first.
    pub backup_worlds: bool,
    /// How many mod snapshots the instance keeps. Zero takes none.
    pub snapshot_limit: u32,
    /// Whether the instance follows the latest version and moved by itself, so no question is asked and no alert is shown.
    pub unattended: bool,
}

/// Runs a migration. The sipper reports progress and resolves to the instance as it now stands, or to the reason the migration
/// stopped, in which case the instance is as it was.
pub(crate) fn migrate(request: MigrateRequest, db: Database) -> impl Sipper<Result<Instance, String>, InstallProgress> {
    sipper(move |mut progress: ProgressSender<InstallProgress>| async move {
        let ws = workspace_of(&request.paths, &request.instance);
        let mut unwritten = Unwritten::new(ws.clone());
        ws.create()?;
        let outcome = run(&request, &db, &ws, &mut progress).await;
        unwritten.disarm();
        if outcome.is_err() {
            roll_back(ws).await;
        }
        outcome
    })
}

async fn run(request: &MigrateRequest, db: &Database, ws: &Workspace, progress: &mut ProgressSender<InstallProgress>) -> Result<Instance, String> {
    let client = lodestone_net::client();
    let prepared = prepare_game(&request.paths, &client, &request.target, progress).await?;
    let staged = ws.staging().join("mods");
    let items = request
        .changes
        .install
        .iter()
        .map(|install| {
            let file = &install.release.file;
            Item {
                url: Some(file.url.clone()),
                path: staged.join(&file.name),
                sha1: file.sha1.clone(),
                size: file.size,
            }
        })
        .collect();
    fetch_jars(progress, &client, items, Stage::Mods).await?;

    report(progress, Stage::Backup, None, String::new()).await;
    if request.backup_worlds {
        back_up_worlds(ws.instance().to_path_buf()).await?;
    }
    let records: HashMap<String, ModSource> = db
        .mod_sources_of(&request.instance.id)
        .await?
        .into_iter()
        .map(|record| (record.file_name.clone(), record))
        .collect();
    keep_mods(request, ws, &records).await?;

    report(progress, Stage::Apply, None, String::new()).await;
    let _folder = ensure::lock(format!("mods:{}", ws.instance().join("mods").display())).await;
    let token = new_id();
    let applied = {
        let (changes, ws, token) = (request.changes.clone(), ws.clone(), token.clone());
        tokio::task::spawn_blocking(move || apply(&changes, &ws, token))
            .await
            .map_err(|error| error.to_string())??
    };
    let mut instance = switched(request.instance.clone(), &request.target, &prepared);
    instance.mod_count = applied.mod_count;
    let sources = applied.sources(&instance.id, &records);
    db.commit_migration(&instance, &applied.moved, &sources, &token).await?;
    settle_committed(ws).await;
    report(progress, Stage::Finish, None, instance.name.clone()).await;
    Ok(instance)
}

/// Takes a snapshot of every mod, so the Snapshots tab can put them back. An instance that keeps no snapshots, or has no mods, takes
/// none.
async fn keep_mods(request: &MigrateRequest, ws: &Workspace, records: &HashMap<String, ModSource>) -> Result<(), String> {
    if request.snapshot_limit == 0 {
        return Ok(());
    }
    let folder = ws.instance().to_path_buf();
    let mods = folder.join("mods");
    let read = mods.clone();
    let rows: Vec<Row> = tokio::task::spawn_blocking(move || jar_files::scan(&read))
        .await
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|file| Row {
            source: records.get(&file.file_name).cloned(),
            file,
            update: None,
            library: false,
            duplicate: false,
        })
        .collect();
    if rows.is_empty() {
        return Ok(());
    }
    let instance = &request.instance;
    let (snapshot, local) = snapshot_actions::gather(
        &instance.mc_version,
        instance.loader.to_db().to_string(),
        &mods,
        &rows.iter().collect::<Vec<&Row>>(),
    );
    let dir = snapshot_store::dir(&folder);
    snapshot_actions::write(dir, SnapshotKind::Migration, snapshot, local, request.snapshot_limit).await
}

/// What applying the changes left in `mods/`.
#[derive(Debug)]
struct Applied {
    /// The jars moved out of the way, whose records go.
    moved: Vec<String>,
    /// The jars written.
    installed: Vec<Install>,
    /// The jars switched off, by the name each had and the name it has now.
    disabled: Vec<(String, String)>,
    mod_count: u32,
}

impl Applied {
    /// The records of the jars the migration wrote or renamed. A switched-off jar keeps the record it had.
    fn sources(&self, instance: &str, records: &HashMap<String, ModSource>) -> Vec<ModSource> {
        let written = self.installed.iter().map(|install| {
            let release = &install.release;
            ModSource {
                instance: instance.to_string(),
                platform: release.source.key().to_string(),
                project_id: release.project_id.clone(),
                version_id: release.version.id.clone(),
                version_number: Some(release.version.version_number.clone()),
                name: release.name.clone(),
                file_name: install.file_name(),
                sha1: release.file.sha1.clone(),
            }
        });
        let renamed = self.disabled.iter().filter_map(|(from, to)| {
            records.get(from).map(|record| ModSource {
                file_name: to.clone(),
                ..record.clone()
            })
        });
        written.chain(renamed).collect()
    }
}

/// Carries out the changes under a journal, which names every path before the first move. A mod the changes name that is no longer in
/// the folder stops the migration, since the choices were made about another set of mods.
fn apply(changes: &Changes, ws: &Workspace, token: String) -> Result<Applied, String> {
    let mods = ws.instance().join(shared_library::folder_name(lodestone_platforms::ContentType::Mod));
    std::fs::create_dir_all(&mods).map_err(|error| error.to_string())?;
    let staged = ws.staging().join("mods");
    let install = needed(changes, &mods, &staged);

    let mut moved: BTreeSet<String> = install.iter().filter_map(|install| install.replaces.clone()).collect();
    moved.extend(changes.disable.iter().cloned());
    if moved.iter().any(|name| !mods.join(name).is_file()) {
        return Err(lang::t("migrate.changed").to_string());
    }
    let disabled: Vec<(String, String)> = changes
        .disable
        .iter()
        .filter_map(|name| Some((name.clone(), switched_name(name, false)?)))
        .collect();
    // What each new name is written from. Two jars that move onto one name write it once.
    let mut writes: BTreeMap<String, PathBuf> = BTreeMap::new();
    for install in &install {
        writes
            .entry(install.file_name())
            .or_insert_with(|| staged.join(&install.release.file.name));
    }
    for (from, to) in &disabled {
        writes.entry(to.clone()).or_insert_with(|| ws.moved().join("mods").join(from));
    }
    // A file already under a name the migration writes makes way too, and the snapshot holds a copy of it.
    moved.extend(writes.keys().filter(|name| mods.join(name).is_file()).cloned());

    let path = |name: &String| format!("mods/{name}");
    ws.write_journal(&Journal {
        token,
        moved: moved.iter().map(path).collect(),
        created: writes.keys().filter(|name| !moved.contains(*name)).map(path).collect(),
    })?;
    for name in &moved {
        move_file(&mods.join(name), &ws.moved().join("mods").join(name))?;
    }
    for (name, from) in &writes {
        // The original of a switched-off jar stays in the workspace, so the rollback finds it there.
        std::fs::copy(from, mods.join(name)).map_err(|error| format!("{name}: {error}"))?;
    }
    let mut named = BTreeSet::new();
    Ok(Applied {
        moved: moved.into_iter().collect(),
        installed: install.into_iter().filter(|install| named.insert(install.file_name())).collect(),
        disabled,
        mod_count: jar_files::count(&mods) as u32,
    })
}

/// The jars to write. A new dependency is left out when a jar that stays on already declares its id, which is how a copy from another
/// platform is recognised.
fn needed(changes: &Changes, mods: &Path, staged: &Path) -> Vec<Install> {
    let going: BTreeSet<&String> = changes
        .install
        .iter()
        .filter_map(|install| install.replaces.as_ref())
        .chain(&changes.disable)
        .collect();
    let id_of = |install: &Install| jar_files::declared(&staged.join(&install.release.file.name)).map(|jar: Declared| jar.id);
    let mut held: BTreeSet<String> = jar_files::held(mods)
        .into_iter()
        .filter(|(name, _)| !going.contains(name) && !name.ends_with(".disabled"))
        .map(|(_, jar)| jar.id)
        .collect();
    let (dependencies, replacements): (Vec<&Install>, Vec<&Install>) = changes.install.iter().partition(|install| install.replaces.is_none());
    if dependencies.is_empty() {
        return replacements.into_iter().cloned().collect();
    }
    held.extend(
        replacements
            .iter()
            .filter(|install| !install.disabled)
            .filter_map(|install| id_of(install)),
    );
    let mut install: Vec<Install> = replacements.into_iter().cloned().collect();
    for dependency in dependencies {
        if id_of(dependency).is_none_or(|id| held.insert(id)) {
            install.push(dependency.clone());
        }
    }
    install
}

#[cfg(test)]
#[path = "../../../../tests/app/install/migrate/mod.rs"]
mod tests;
