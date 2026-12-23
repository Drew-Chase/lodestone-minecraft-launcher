//! The migration wizard's root side: it opens the wizard on an instance, loads the versions and the loader's builds, scans the mods,
//! queues the migration, and hears how it ended. The page is in `pages/migrate`, and the migration itself in `install::migrate`.

use std::path::PathBuf;

use iced::Task;
use tracing::{info, warn};

use super::components::alert::Alert;
use super::install::catalog;
use super::install::game::Game;
use super::install::migrate::MigrateRequest;
use super::install::migrate::plan::{Changes, Scan};
use super::install::migrate::scan::scan;
use super::launch::GameMessage;
use super::pages::Page;
use super::pages::instance::Tab;
use super::pages::instance::files;
use super::pages::library::instance::{Instance, InstanceState, Loader};
use super::pages::migrate::{Message, Outcome, State, Step};
use super::{LodestoneAppMessage, LodestoneLauncher, downloads, lang, notifications};

fn wizard(message: Message) -> LodestoneAppMessage {
    LodestoneAppMessage::Migrate(message)
}

impl LodestoneLauncher {
    /// Why the instance cannot be moved now, as the key of the line that says so: it is locked, its game runs, or a job holds it.
    pub(super) fn migration_refusal(&self, instance: &Instance) -> Option<&'static str> {
        let id = instance.id.as_str();
        if instance.locked {
            Some("migrate.locked")
        } else if self.games.is_active(id) || instance.state == InstanceState::Playing {
            Some("migrate.running")
        } else if self.downloads.job_for_instance(id).is_some() || self.library.pending_install(id).is_some() {
            Some("migrate.busy")
        } else {
            None
        }
    }

    /// Opens the wizard on the instance `id`, on `version` when one was picked already. A wizard whose migration of this instance still
    /// runs is shown again as it is.
    pub(super) fn open_migration(&mut self, id: &str, version: Option<String>) -> Task<LodestoneAppMessage> {
        let Some(instance) = self.library.instance(id) else {
            return Task::none();
        };
        let shown = self.migrate.instance.as_ref().is_some_and(|shown| shown.id == id);
        if shown && self.migrate.job.is_some() && self.migrate.outcome.is_none() {
            return self.navigate(Page::Migrate);
        }
        if let Some(reason) = self.migration_refusal(&instance) {
            let message = lang::t_with(reason, &[("name", instance.name.as_str())]);
            return self.alerts.show(Alert::warn(message)).discard();
        }
        info!("Opening the migration wizard for {}", instance.name);
        let folder = self.paths.instance(&instance.directory_name);
        let followed = instance.settings.follow.map(|follow| self.follow.latest_for(follow.channel));
        self.migrate = State::new(instance, version, self.migrate.generation + 1);
        self.migrate.set_followed(followed);
        let worlds = Task::perform(count_worlds(folder), |count| wizard(Message::WorldsCounted(count)));
        Task::batch([self.navigate(Page::Migrate), load_versions(), worlds])
    }

    /// Carries out one message of the wizard.
    pub(super) fn migrate_message(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        match message {
            Message::Leave => return Task::done(LodestoneAppMessage::NavBack),
            Message::VersionsLoaded(result) => {
                self.migrate.set_versions(result);
                return self.load_target_builds();
            }
            Message::Version(version) => {
                self.migrate.pick_version(version);
                return self.load_target_builds();
            }
            Message::BuildsLoaded { minecraft, result } => self.migrate.set_builds(&minecraft, result),
            Message::Build(build) => self.migrate.pick_build(build),
            Message::Snapshots(on) => self.migrate.set_snapshots(on),
            Message::WorldsCounted(count) => self.migrate.set_worlds(count),
            Message::Next => {
                return match self.migrate.step {
                    Step::Target => self.scan_for_migration(),
                    Step::Mods => {
                        self.migrate.review();
                        Task::none()
                    }
                    Step::Review => self.start_migration(),
                    Step::Run => Task::none(),
                };
            }
            Message::Previous => self.migrate.previous(),
            Message::Retry => {
                if self.migrate.step != Step::Target {
                    self.migrate.forget_scan();
                    return self.scan_for_migration();
                }
                if self.migrate.versions_failed() {
                    self.migrate.retry_versions();
                    return load_versions();
                }
                self.migrate.reset_builds();
                return self.load_target_builds();
            }
            Message::Scanned { generation, result } => self.migrate.set_scan(generation, result.map(|scan| *scan)),
            Message::ProblemsOnly(on) => self.migrate.set_problems_only(on),
            Message::Choose { file, choice } => self.migrate.choose(file, choice),
            Message::ChooseAll { section, choice } => self.migrate.choose_all(section, choice),
            Message::BackUp(on) => self.migrate.set_backup(on),
            Message::Acknowledge(on) => self.migrate.set_acknowledged(on),
            Message::CancelJob => {
                return match self.migrate.job {
                    Some(job) => self.downloads_message(downloads::Message::Cancel(job)),
                    None => Task::none(),
                };
            }
            Message::Play => {
                return match self.migrated_instance() {
                    Some(id) => Task::batch([
                        self.open_instance_page(&id, Tab::Content),
                        Task::done(LodestoneAppMessage::Game(GameMessage::Launch(id))),
                    ]),
                    None => Task::none(),
                };
            }
            Message::OpenInstance => {
                return match self.migrated_instance() {
                    Some(id) => self.open_instance_page(&id, Tab::Content),
                    None => Task::none(),
                };
            }
        }
        Task::none()
    }

    fn migrated_instance(&self) -> Option<String> {
        self.migrate.instance.as_ref().map(|instance| instance.id.clone())
    }

    /// Asks for the loader's builds for the version picked. Vanilla has none.
    fn load_target_builds(&self) -> Task<LodestoneAppMessage> {
        let (Some(instance), Some(version)) = (&self.migrate.instance, self.migrate.version()) else {
            return Task::none();
        };
        if instance.loader == Loader::Vanilla {
            return Task::none();
        }
        let (loader, minecraft) = (instance.loader, version.to_owned());
        let asked = minecraft.clone();
        Task::perform(async move { catalog::loader_builds(loader, &asked).await }, move |result| {
            wizard(Message::BuildsLoaded {
                minecraft: minecraft.clone(),
                result,
            })
        })
    }

    /// Scans the instance's mods for the target, unless the scan there is for the same one.
    fn scan_for_migration(&mut self) -> Task<LodestoneAppMessage> {
        let (Some(db), Some(instance)) = (self.db.clone(), self.migrate.instance.clone()) else {
            return Task::none();
        };
        let Some(target) = self.migrate.begin_scan() else {
            return Task::none();
        };
        let generation = self.migrate.generation;
        let mods = self.paths.instance(&instance.directory_name).join("mods");
        Task::perform(scan(db, instance.id, mods, target), move |result| {
            wizard(Message::Scanned {
                generation,
                result: result.map(Box::new),
            })
        })
    }

    /// Queues the migration the wizard reviewed.
    fn start_migration(&mut self) -> Task<LodestoneAppMessage> {
        if !self.migrate.can_start() {
            return Task::none();
        }
        let (Some(id), Some(target), Some(changes)) = (self.migrated_instance(), self.migrate.target(), self.migrate.changes()) else {
            return Task::none();
        };
        // The library's copy is the current one: the instance may have been edited while the wizard was open.
        let Some(instance) = self.library.instance(&id) else {
            return Task::none();
        };
        if let Some(reason) = self.migration_refusal(&instance) {
            let message = lang::t_with(reason, &[("name", instance.name.as_str())]);
            return self.alerts.show(Alert::warn(message)).discard();
        }
        let disabled = self.migrate.scan().map(|scan| names_of(scan, &changes)).unwrap_or_default();
        let job = self.queue_migration(instance, target, changes, disabled, self.migrate.backs_up(), false);
        self.migrate.started(job);
        Task::batch([self.start_ready_downloads(), self.refresh_totals()])
    }

    /// Puts a migration in the download queue and returns its job.
    pub(super) fn queue_migration(
        &mut self,
        instance: Instance,
        target: Game,
        changes: Changes,
        disabled: Vec<String>,
        backup_worlds: bool,
        unattended: bool,
    ) -> u64 {
        info!("Moving {} from {} to {}", instance.name, instance.mc_version, target.minecraft_version);
        let snapshot_limit = instance.settings.resolved_snapshot_limit(&self.settings_values.instance_defaults);
        self.downloads.enqueue_migration(MigrateRequest {
            paths: self.paths.clone(),
            instance,
            target,
            changes,
            disabled,
            backup_worlds,
            snapshot_limit,
            unattended,
        })
    }

    /// Ends a migration. The library and every list that reads the instance's mods load again, and the wizard shows how it went.
    pub(super) fn migration_finished(&mut self, job: u64, result: Result<Instance, String>) -> Task<LodestoneAppMessage> {
        let Some(request) = self.downloads.migration_start(job) else {
            return Task::none();
        };
        let watched = self.migrate.job == Some(job);
        self.downloads.finish(job, result.as_ref().map(|_| ()).map_err(Clone::clone));
        match result {
            Ok(moved) => {
                info!("Moved {} to Minecraft {}", moved.name, moved.mc_version);
                let notice = self.record_notification(notifications::game_updated(job, &moved, &request.disabled));
                if watched {
                    let replaced = request.changes.install.iter().filter(|install| install.replaces.is_some()).count();
                    self.migrate.outcome = Some(Outcome::Done {
                        updated: replaced,
                        added: request.changes.install.len() - replaced,
                        disabled: request.changes.disable.len(),
                    });
                }
                let id = moved.id.clone();
                self.mod_checks.remove(&id);
                let save = self.save_moved(moved, !request.unattended);
                let shown = self.instance_page.instance().is_some_and(|instance| instance.id == id);
                let rescan = if shown { self.rescan_mods() } else { Task::none() };
                Task::batch([
                    notice,
                    save.chain(self.load_instances()),
                    self.load_added_content(),
                    self.load_mod_sources(),
                    rescan,
                ])
            }
            Err(error) => {
                warn!("Moving {} to another version failed: {error}", request.instance.name);
                if request.unattended {
                    return self.follow_failed(job, &request, &error);
                }
                if watched {
                    self.migrate.outcome = Some(Outcome::Failed(error.clone()));
                }
                if watched && self.router.current() == Page::Migrate {
                    return Task::none();
                }
                let message = lang::t_with(
                    "migrate.failed_alert",
                    &[("name", request.instance.name.as_str()), ("error", error.as_str())],
                );
                self.alerts.show(Alert::error(message)).discard()
            }
        }
    }

    /// Saves a moved instance over the library's copy. Only the game it runs comes from the migration: a name or a setting changed while
    /// it ran is kept. A move the user made to a version that is not the latest ends following it, or the instance would move right back.
    fn save_moved(&mut self, moved: Instance, by_hand: bool) -> Task<LodestoneAppMessage> {
        let mut instance = self.library.instance(&moved.id).unwrap_or_else(|| moved.clone());
        instance.mc_version = moved.mc_version;
        instance.loader_version = moved.loader_version;
        instance.version_id = moved.version_id;
        instance.java_component = moved.java_component;
        instance.mod_count = moved.mod_count;
        if by_hand {
            self.follow.keep_or_end(&mut instance);
        }
        self.save_instance(instance, None)
    }

    /// Hears that a job was cancelled. The wizard goes back to its review when the job was its own.
    pub(super) fn migration_cancelled(&mut self, job: u64) {
        if self.migrate.job == Some(job) {
            self.migrate.stopped();
        }
    }
}

/// The names of the mods `changes` switches off, as the mods list shows them.
pub(super) fn names_of(scan: &Scan, changes: &Changes) -> Vec<String> {
    scan.mods
        .iter()
        .filter(|found| changes.disable.contains(&found.file.file_name))
        .map(|found| found.file.name.clone())
        .collect()
}

fn load_versions() -> Task<LodestoneAppMessage> {
    Task::perform(catalog::versions(), |result| wizard(Message::VersionsLoaded(result)))
}

async fn count_worlds(folder: PathBuf) -> usize {
    tokio::task::spawn_blocking(move || files::scan_worlds(&folder).len())
        .await
        .unwrap_or_default()
}
