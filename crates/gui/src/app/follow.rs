//! Following the latest Minecraft version: an instance set to it moves onto each new release or snapshot by itself, with its mods, while
//! the launcher runs. It only moves forward, never while its game runs, and always backs its worlds up.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::Task;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::database::Database;
use super::install::catalog;
use super::install::game::Game;
use super::install::migrate::MigrateRequest;
use super::install::migrate::plan::{Changes, Scan};
use super::install::migrate::scan::scan;
use super::migrate::names_of;
use super::pages::library::instance::{Instance, Loader};
use super::pages::migrate::newest_build;
use super::{LodestoneAppMessage, LodestoneLauncher, notifications};

/// How often Mojang's list is read while an instance follows it.
pub const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
/// How long an instance that waits for its mods or its loader is left before they are looked up again.
const RESCAN_AFTER: Duration = Duration::from_secs(60 * 60);

/// Which version an instance follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Release,
    Snapshot,
}

/// What happens when a new version is out and some mods are not ready for it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unready {
    /// The instance stays where it is until every mod is.
    #[default]
    Wait,
    /// The mods are switched off, and the instance moves.
    Disable,
}

/// How an instance follows the latest version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Follow {
    pub channel: Channel,
    #[serde(default)]
    pub unready: Unready,
}

/// Mojang's version list, as following needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
    /// Every version's id, newest first.
    pub ids: Vec<String>,
}

impl Latest {
    pub fn of(&self, channel: Channel) -> &str {
        match channel {
            Channel::Release => &self.release,
            Channel::Snapshot => &self.snapshot,
        }
    }

    /// The version an instance on `current` moves to: the channel's latest, when it is newer than `current`. A version the list does not
    /// know is never moved from.
    pub fn next(&self, channel: Channel, current: &str) -> Option<&str> {
        let latest = self.of(channel);
        let place = |id: &str| self.ids.iter().position(|known| known == id);
        (place(latest)? < place(current)?).then_some(latest)
    }
}

/// What a look at an instance's new version found.
#[derive(Debug, Clone)]
pub enum Ready {
    /// The instance can move.
    Go { target: Game, changes: Changes, disabled: Vec<String> },
    /// It waits: this many mods are not ready, or its loader has no build when the count is zero.
    Wait(usize),
}

#[derive(Debug, Clone)]
pub enum Message {
    /// The clock ticked.
    CheckDue,
    Latest(Result<Latest, String>),
    /// The last run of an instance ended, so a version it waited to move to can go ahead.
    GameEnded(String),
    Looked {
        id: String,
        version: String,
        follow: Follow,
        result: Result<Box<Ready>, String>,
    },
}

/// What the launcher remembers of the instances that follow, for this session.
#[derive(Debug, Default)]
pub struct Following {
    latest: Option<Latest>,
    /// Whether the check at startup ran.
    started: bool,
    /// The instances being looked at.
    looking: HashSet<String>,
    /// When each waiting instance was last looked at, and for which version.
    waiting: HashMap<String, (String, Instant)>,
    /// The version each instance failed to move to, which is not tried again before the next start.
    failed: HashMap<String, String>,
}

impl Following {
    /// The latest version of `channel`, once Mojang's list was read.
    pub fn latest_for(&self, channel: Channel) -> Option<String> {
        self.latest.as_ref().map(|latest| latest.of(channel).to_owned())
    }

    /// Ends following on an instance that was moved by hand to a version other than the latest. It would move right back otherwise.
    pub fn keep_or_end(&self, instance: &mut Instance) {
        let Some(follow) = instance.settings.follow else { return };
        if self.latest_for(follow.channel).as_deref() != Some(instance.mc_version.as_str()) {
            instance.settings.follow = None;
        }
    }

    /// The version `instance` should be looked at for now.
    fn due(&self, instance: &Instance, now: Instant) -> Option<String> {
        let follow = instance.settings.follow?;
        // A modpack's instance stays on the version its pack is for.
        if instance.locked || instance.source_project_id.is_some() || self.looking.contains(&instance.id) {
            return None;
        }
        let version = self.latest.as_ref()?.next(follow.channel, &instance.mc_version)?;
        if self.failed.get(&instance.id).is_some_and(|failed| failed == version) {
            return None;
        }
        let rested = self
            .waiting
            .get(&instance.id)
            .is_none_or(|(waited, since)| waited != version || now.duration_since(*since) >= RESCAN_AFTER);
        rested.then(|| version.to_owned())
    }
}

/// Reads what an instance's mods do about a new version: every one is ready, some are switched off, or the instance waits. A failed
/// look-up always waits, since it says nothing about the mod.
fn settle(scan: &Scan, unready: Unready, target: Game) -> Ready {
    let choices = match unready {
        _ if scan.all_ready() => Some(scan.defaults()),
        Unready::Wait => None,
        Unready::Disable => scan.disable_unready(),
    };
    let changes = choices.and_then(|choices| {
        // Moving a mod whose requirement is switched off would stop the game from starting.
        let whole = scan.broken(&choices).is_empty();
        whole.then(|| scan.changes(&choices)).flatten()
    });
    match changes {
        Some(changes) => Ready::Go {
            disabled: names_of(scan, &changes),
            target,
            changes,
        },
        None => Ready::Wait(scan.mods.iter().filter(|found| found.is_problem()).count().max(1)),
    }
}

/// Looks at whether an instance can move to `version`: its loader has a build, and its mods are ready or may be switched off.
async fn look(db: Database, id: String, mods: PathBuf, loader: Loader, version: String, unready: Unready) -> Result<Ready, String> {
    let loader_version = match loader {
        Loader::Vanilla => None,
        loader => match newest_build(&catalog::loader_builds(loader, &version).await?) {
            Some(build) => Some(build),
            None => return Ok(Ready::Wait(0)),
        },
    };
    let target = Game {
        minecraft_version: version,
        loader,
        loader_version,
    };
    let scan = scan(db, id, mods, target.clone()).await?;
    Ok(settle(&scan, unready, target))
}

fn follow(message: Message) -> LodestoneAppMessage {
    LodestoneAppMessage::Follow(message)
}

impl LodestoneLauncher {
    /// Whether any instance follows the latest version, so the clock is worth running.
    pub(super) fn any_following(&self) -> bool {
        self.library.instances().iter().any(|instance| instance.settings.follow.is_some())
    }

    /// Reads the version list once the library is first known, when an instance follows it.
    pub(super) fn follow_at_start(&mut self) -> Task<LodestoneAppMessage> {
        if self.follow.started || self.db.is_none() {
            return Task::none();
        }
        self.follow.started = true;
        self.follow_message(Message::CheckDue)
    }

    pub(super) fn follow_message(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        match message {
            Message::CheckDue if self.any_following() => Task::perform(catalog::latest(), |result| follow(Message::Latest(result))),
            Message::CheckDue => Task::none(),
            Message::Latest(Ok(latest)) => {
                self.follow.latest = Some(latest);
                let ids: Vec<String> = self.library.instances().iter().map(|instance| instance.id.clone()).collect();
                let looks: Vec<_> = ids.iter().map(|id| self.look_at(id)).collect();
                Task::batch(looks)
            }
            Message::Latest(Err(error)) => {
                warn!("Reading the latest Minecraft version failed: {error}");
                Task::none()
            }
            Message::GameEnded(id) => self.look_at(&id),
            Message::Looked { id, version, follow, result } => self.looked(id, version, follow, result.map(|ready| *ready)),
        }
    }

    /// Looks at the instance `id`, when a version it follows is due and nothing holds the instance.
    fn look_at(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        let (Some(db), Some(instance)) = (self.db.clone(), self.library.instance(id)) else {
            return Task::none();
        };
        let (Some(follows), Some(version)) = (instance.settings.follow, self.follow.due(&instance, Instant::now())) else {
            return Task::none();
        };
        if self.follow_held(&instance) {
            return Task::none();
        }
        info!("{} follows the latest version: looking at {version}", instance.name);
        self.follow.looking.insert(instance.id.clone());
        let mods = self.paths.instance(&instance.directory_name).join("mods");
        let id = instance.id.clone();
        let looking = look(db, instance.id, mods, instance.loader, version.clone(), follows.unready);
        Task::perform(looking, move |result| {
            follow(Message::Looked {
                id: id.clone(),
                version: version.clone(),
                follow: follows,
                result: result.map(Box::new),
            })
        })
    }

    /// Whether the instance is left alone for now: its game or a job holds it, or its wizard is open.
    fn follow_held(&self, instance: &Instance) -> bool {
        let in_wizard =
            self.router.current() == super::pages::Page::Migrate && self.migrate.instance.as_ref().is_some_and(|shown| shown.id == instance.id);
        in_wizard || self.migration_refusal(instance).is_some()
    }

    fn looked(&mut self, id: String, version: String, follows: Follow, result: Result<Ready, String>) -> Task<LodestoneAppMessage> {
        self.follow.looking.remove(&id);
        let Some(instance) = self.library.instance(&id) else {
            return Task::none();
        };
        // The instance can have changed meanwhile: a game started, or its setting was edited. An edit is looked at again at once.
        if instance.settings.follow != Some(follows) {
            return self.look_at(&id);
        }
        if self.follow_held(&instance) {
            return Task::none();
        }
        match result {
            Ok(Ready::Go { target, changes, disabled }) => {
                self.follow.waiting.remove(&id);
                self.queue_migration(instance, target, changes, disabled, true, true);
                Task::batch([self.start_ready_downloads(), self.refresh_totals()])
            }
            Ok(Ready::Wait(count)) => {
                info!("{} waits to move to {version}: {count} mods are not ready", instance.name);
                self.follow.waiting.insert(id, (version.clone(), Instant::now()));
                self.record_notification(notifications::game_update_waiting(&instance, &version, count))
            }
            Err(error) => {
                warn!("Looking at {version} for {} failed: {error}", instance.name);
                Task::none()
            }
        }
    }

    /// Reports an unattended move that failed. The version is not tried again before the next start.
    pub(super) fn follow_failed(&mut self, job: u64, request: &MigrateRequest, error: &str) -> Task<LodestoneAppMessage> {
        let version = &request.target.minecraft_version;
        self.follow.failed.insert(request.instance.id.clone(), version.clone());
        self.record_notification(notifications::game_update_failed(job, &request.instance, version, error))
    }

    /// Hears that the user stopped an unattended move, which then waits for the next start as a failed one does.
    pub(super) fn follow_cancelled(&mut self, request: &MigrateRequest) {
        self.follow
            .failed
            .insert(request.instance.id.clone(), request.target.minecraft_version.clone());
    }

    /// Hears that the instance's follow setting changed: what it waited for or failed at no longer counts, and the list is read again.
    pub(super) fn follow_changed(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        self.follow.waiting.remove(id);
        self.follow.failed.remove(id);
        self.follow_message(Message::CheckDue)
    }
}

#[cfg(test)]
#[path = "../../tests/app/follow.rs"]
mod tests;
