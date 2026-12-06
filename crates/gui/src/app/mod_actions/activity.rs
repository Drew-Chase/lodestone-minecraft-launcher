//! A mod's access log, and reading the logs monitored runs leave. A run's log is read into the database when its game
//! exits, and any log a launcher never read (it was closed while the game ran) is read at the next start. The access log
//! dialog reads a mod's rows from the database and scores each one.

use super::*;
use crate::app::activity::{self, ingest, resolve, risk};
use crate::app::launch_settings::LaunchChange;
use crate::app::pages::instance::mods::{AccessLog, LogData, Scored};
use crate::app::pages::instance::settings::Edit;

impl LodestoneLauncher {
    /// Opens the access log of a mod, and reads its rows.
    pub(super) fn open_access_log(&mut self, file_name: String) -> Task<LodestoneAppMessage> {
        let Some(row) = self.instance_page.mods().row(&file_name) else {
            return Task::none();
        };
        let key = resolve::key_of(&row.file.file_name, row.file.id.as_deref());
        let name = row.file.name.clone();
        let monitoring = self
            .instance_page
            .instance()
            .is_some_and(|instance| instance.settings.resolve(&self.settings_values.instance_defaults).monitor_mods);
        self.instance_page.mods_mut().open_dialog(Dialog::AccessLog(Box::new(AccessLog::new(
            name,
            key.clone(),
            monitoring,
            activity::available(),
        ))));
        self.load_access_log(key)
    }

    /// Reads the rows of the mod `key` in the shown instance, and scores them off the UI thread.
    fn load_access_log(&self, key: String) -> Task<LodestoneAppMessage> {
        let (Some(context), Some(db)) = (self.mods_context(), self.db.clone()) else {
            return Task::none();
        };
        let generation = self.instance_page.generation();
        let instance = context.instance.id.clone();
        let data_root = self.paths.root();
        let answered = key.clone();
        Task::perform(read_log(db, instance, key, context.folder, data_root), move |result| {
            LodestoneAppMessage::ModActions(Message::AccessLog {
                generation,
                key: answered.clone(),
                result,
            })
        })
    }

    /// The rows of an access log arrived. They fill the dialog if it is still open for the same mod.
    pub(super) fn access_log_read(&mut self, key: &str, result: Result<LogData, String>) {
        if let Some(Dialog::AccessLog(log)) = self.instance_page.mods_mut().dialog_mut()
            && log.key == key
        {
            log.set_data(result);
        }
    }

    /// The open access log's key, when one is open.
    fn open_log_key(&self) -> Option<String> {
        match self.instance_page.mods().dialog() {
            Some(Dialog::AccessLog(log)) => Some(log.key.clone()),
            _ => None,
        }
    }

    /// Forgets the open log's mod, in every run, and shows the log again.
    pub(super) fn clear_access_log(&mut self) -> Task<LodestoneAppMessage> {
        let (Some(key), Some(context), Some(db)) = (self.open_log_key(), self.mods_context(), self.db.clone()) else {
            return Task::none();
        };
        let generation = self.instance_page.generation();
        let instance = context.instance.id.clone();
        let answered = key.clone();
        Task::perform(async move { db.clear_activity_of(&instance, &key).await }, move |result| {
            LodestoneAppMessage::ModActions(Message::LogCleared {
                generation,
                key: answered.clone(),
                result,
            })
        })
    }

    /// The log was cleared, or could not be. The dialog reads its rows again either way.
    pub(super) fn access_log_cleared(&mut self, key: String, result: Result<(), String>) -> Task<LodestoneAppMessage> {
        if let Err(error) = result {
            warn!("Could not clear the access log of {key}: {error}");
        }
        if self.open_log_key().as_deref() == Some(key.as_str()) {
            self.load_access_log(key)
        } else {
            Task::none()
        }
    }

    /// Turns Monitor mod activity on for the shown instance, from the access log's empty state.
    pub(super) fn monitor_from_log(&mut self) -> Task<LodestoneAppMessage> {
        if let Some(Dialog::AccessLog(log)) = self.instance_page.mods_mut().dialog_mut() {
            log.monitoring = true;
        }
        self.edit_instance(Edit::Launch(LaunchChange::MonitorMods(true)))
    }

    /// Reads the log the monitored run of `instance` left at `log`, once its game has exited.
    pub(in crate::app) fn ingest_activity(&self, instance: &str, log: PathBuf) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let folder = self.library.instance(instance).map(|record| self.paths.instance(&record.directory_name));
        let instance = instance.to_owned();
        Task::perform(
            async move {
                ingest_one(&db, &instance, folder, log).await;
                vec![instance]
            },
            |instances| LodestoneAppMessage::ModActions(Message::ActivityRead { instances }),
        )
    }

    /// Reads the run logs no game is still writing: the ones whose runs ended while no launcher watched. `live` holds the logs
    /// of the runs this launcher found still going.
    pub(in crate::app) fn sweep_activity(&self, live: Vec<PathBuf>) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let paths = self.paths.clone();
        Task::perform(
            async move {
                let waiting = tokio::task::spawn_blocking(activity::waiting_logs).await.unwrap_or_default();
                let waiting: Vec<(String, PathBuf)> = waiting.into_iter().filter(|(_, log)| !live.contains(log)).collect();
                if waiting.is_empty() {
                    return Vec::new();
                }
                let folders: HashMap<String, PathBuf> = match db.instances().await {
                    Ok(instances) => instances
                        .into_iter()
                        .map(|instance| (instance.id.clone(), paths.instance(&instance.directory_name)))
                        .collect(),
                    Err(error) => {
                        warn!("Could not read the instances for their run logs: {error}");
                        return Vec::new();
                    }
                };
                let mut read = Vec::new();
                for (instance, log) in waiting {
                    let folder = folders.get(&instance).cloned();
                    ingest_one(&db, &instance, folder, log).await;
                    if !read.contains(&instance) {
                        read.push(instance);
                    }
                }
                read
            },
            |instances| LodestoneAppMessage::ModActions(Message::ActivityRead { instances }),
        )
    }

    /// Run logs were read. An access log open on one of their instances reads its rows again.
    pub(super) fn activity_read(&mut self, instances: &[String]) -> Task<LodestoneAppMessage> {
        let shown = self.instance_page.instance().map(|instance| instance.id.clone());
        match (shown, self.open_log_key()) {
            (Some(shown), Some(key)) if instances.contains(&shown) => self.load_access_log(key),
            _ => Task::none(),
        }
    }
}

/// Reads one run's log into the database, then removes it. A log whose instance is gone, or that cannot be read, is removed
/// too, so it is not tried at every start. A log the database could not take stays for the next start.
async fn ingest_one(db: &Database, instance: &str, folder: Option<PathBuf>, log: PathBuf) {
    let Some(folder) = folder else {
        activity::remove_run(&log);
        return;
    };
    let mods = folder.join("mods");
    let (id, path) = (instance.to_owned(), log.clone());
    let rows = tokio::task::spawn_blocking(move || ingest::read(&path, &id, &mods)).await;
    let rows = match rows {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => {
            warn!("Could not read the activity log {}: {error}", log.display());
            activity::remove_run(&log);
            return;
        }
        Err(error) => {
            warn!("Could not read the activity log {}: {error}", log.display());
            return;
        }
    };
    if !rows.is_empty()
        && let Err(error) = db.record_activity(instance, &rows).await
    {
        warn!("Could not keep the activity of {instance}: {error}");
        return;
    }
    let path = log.clone();
    let _ = tokio::task::spawn_blocking(move || activity::remove_run(&path)).await;
}

/// The kept rows of the mod `key` in `instance`, each scored against the instance's folder and the launcher's data folder.
async fn read_log(db: Database, instance: String, key: String, folder: PathBuf, data_root: PathBuf) -> Result<LogData, String> {
    let rows = db.activity_of(&instance, &key).await?;
    let runs = db.activity_runs(&instance).await?;
    let scored = tokio::task::spawn_blocking(move || {
        let context = risk::Context::new(&folder, &data_root);
        rows.into_iter()
            .map(|row| Scored {
                assessment: risk::assess(&row.kind, &row.operation, &row.target, &context),
                row,
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|error| error.to_string())?;
    // Only the runs this mod has rows in are offered.
    let mut own: Vec<i64> = scored.iter().map(|scored| scored.row.run).collect();
    own.sort_unstable_by(|a, b| b.cmp(a));
    own.dedup();
    let runs = runs.into_iter().filter(|run| own.contains(run)).collect();
    Ok(LogData { rows: scored, runs })
}
