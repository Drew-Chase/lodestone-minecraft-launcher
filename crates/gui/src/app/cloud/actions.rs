//! The root's side of the Cloud tab: linking, push and pull, and the answers they bring back. Request reviews are in
//! [`super::review`].

use iced::Task;
use lodestone_api::model::{Committed, Loader as ApiLoader};
use tracing::{info, warn};

use super::link::{CloudLink, LinkRole};
use super::pull::{self, PullProgress, PullRequest};
use super::push::{self, Kind, PushProgress, PushRequest, Target};
use super::{Failure, Message, pull_text, push_text};
use crate::app::LodestoneLauncher;
use crate::app::downloads::ReinstallJob;
use crate::app::install::game::{Game, switch_game};
use crate::app::lang;
use crate::app::lodestone_account::{self, State as AccountState};
use crate::app::message::LodestoneAppMessage;
use crate::app::pages::Page;
use crate::app::pages::instance::cloud::{Account, Job, Load, Message as TabMessage};
use crate::app::pages::library::instance::{Instance, Loader};

impl LodestoneLauncher {
    /// Reads the links at startup.
    pub(in crate::app) fn load_cloud_links(&self) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        Task::perform(async move { db.cloud_links().await }, |result| {
            LodestoneAppMessage::Cloud(Message::LinksLoaded(result))
        })
    }

    /// The Lodestone account as the Cloud tab needs it.
    fn cloud_account(&self) -> Account {
        match self.lodestone.state() {
            AccountState::SignedIn { user, .. } => Account {
                signed_in: true,
                username: user.username.clone(),
            },
            _ => Account::default(),
        }
    }

    /// The instance the page shows, and its id.
    fn cloud_instance(&self) -> Option<Instance> {
        self.instance_page.instance().cloned()
    }

    /// Fills the Cloud tab in for the instance on screen, and reads what it shows from the API.
    pub(in crate::app) fn open_cloud_tab(&mut self) -> Task<LodestoneAppMessage> {
        let Some(instance) = self.cloud_instance() else {
            return Task::none();
        };
        let account = self.cloud_account();
        let link = self.cloud.link(&instance.id).cloned();
        let signed_in = account.signed_in;
        let busy = self.cloud.busy(&instance.id);
        let tab = self.instance_page.cloud_mut();
        tab.show(account, link.clone());
        if busy {
            tab.set_job(Some(Job {
                label: lang::t("cloud.job.working").to_owned(),
                fraction: None,
            }));
        }
        if !signed_in {
            return Task::none();
        }
        match link {
            Some(link) => {
                let dir = self.paths.instance(&instance.directory_name);
                let id = instance.id.clone();
                let stopped = Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || push::interrupted(&dir).is_some())
                            .await
                            .unwrap_or(false)
                    },
                    move |stopped| {
                        LodestoneAppMessage::Cloud(Message::Interrupted {
                            instance_id: id.clone(),
                            stopped,
                        })
                    },
                );
                Task::batch([
                    self.read_remote(&instance.id, link.cloud_id),
                    self.read_requests(&instance.id, link.cloud_id),
                    stopped,
                ])
            }
            None => self.read_choices(&instance.id),
        }
    }

    /// Carries out what the Cloud tab asked for.
    pub(in crate::app) fn cloud_tab(&mut self, message: TabMessage) -> Task<LodestoneAppMessage> {
        if message.is_local() {
            self.instance_page.cloud_mut().apply(&message);
            return Task::none();
        }
        let Some(instance) = self.cloud_instance() else {
            return Task::none();
        };
        match message {
            TabMessage::SignIn => self.navigate(Page::Settings),
            TabMessage::Create => self.create_cloud_copy(&instance),
            TabMessage::Link(cloud_id) => self.link_to(&instance, cloud_id),
            TabMessage::Unlink => self.unlink(&instance.id),
            TabMessage::Refresh => self.open_cloud_tab(),
            TabMessage::Push => self.start_push(&instance, Kind::Version),
            TabMessage::Pull => self.start_pull(&instance),
            TabMessage::Cancel => {
                self.cloud.cancel(&instance.id);
                Task::none()
            }
            TabMessage::Propose(update_of) => {
                self.instance_page.cloud_mut().open_proposal(update_of);
                Task::none()
            }
            TabMessage::SubmitProposal => self.submit_proposal(&instance),
            other => self.review(&instance, other),
        }
    }

    /// Applies what a cloud job reported.
    pub(in crate::app) fn cloud(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        let shown = self.instance_page.instance().map(|instance| instance.id.clone());
        let on_screen = |id: &str| shown.as_deref() == Some(id);
        match message {
            Message::LinksLoaded(Ok(links)) => {
                self.cloud.set_links(links);
                Task::none()
            }
            Message::LinksLoaded(Err(error)) => {
                warn!("The cloud links could not be read: {error}");
                Task::none()
            }
            Message::Saved(result) => {
                if let Err(error) = result {
                    warn!("A cloud link could not be saved: {error}");
                }
                Task::none()
            }
            Message::Remote { instance_id, result } => {
                let ended = matches!(result, Err(Failure::SignedOut));
                let mut save = Task::none();
                if let Ok(remote) = &result {
                    self.cloud.set_remote(&instance_id, (**remote).clone());
                    if self.refresh_link_from(&instance_id, remote.name.clone(), LinkRole::from_api(remote.role)) {
                        save = self.save_link(&instance_id);
                    }
                }
                if on_screen(&instance_id) {
                    let link = self.cloud.link(&instance_id).cloned();
                    let tab = self.instance_page.cloud_mut();
                    tab.set_link(link);
                    tab.set_remote(load(result));
                }
                if ended { Task::batch([save, self.session_ended()]) } else { save }
            }
            Message::Choices { instance_id, result } => {
                if on_screen(&instance_id) {
                    self.instance_page.cloud_mut().set_choices(load(result));
                }
                Task::none()
            }
            Message::Linked { instance_id, result } => {
                self.cloud.end_job(&instance_id);
                match result {
                    Ok(link) => {
                        info!("Linked instance {instance_id} to cloud instance {}", link.cloud_id);
                        self.cloud.put(link);
                        let save = self.save_link(&instance_id);
                        let refresh = if on_screen(&instance_id) { self.open_cloud_tab() } else { Task::none() };
                        Task::batch([save, refresh])
                    }
                    Err(failure) => self.cloud_failed(&instance_id, &failure),
                }
            }
            Message::PushProgress { instance_id, progress } => {
                if on_screen(&instance_id) {
                    self.instance_page.cloud_mut().set_job(Some(push_job(progress)));
                }
                Task::none()
            }
            Message::Pushed { instance_id, result } => self.pushed(&instance_id, result),
            Message::GameReady {
                instance_id,
                version_id,
                job,
                result,
            } => self.game_ready(&instance_id, version_id, job, result),
            Message::PullProgress { instance_id, progress } => {
                if on_screen(&instance_id) {
                    self.instance_page.cloud_mut().set_job(Some(pull_job(progress)));
                }
                Task::none()
            }
            Message::Pulled { instance_id, result } => self.pulled(&instance_id, result),
            Message::Interrupted { instance_id, stopped } => {
                if stopped && on_screen(&instance_id) && !self.cloud.busy(&instance_id) {
                    self.instance_page.cloud_mut().set_notice(Some(lang::t("cloud.interrupted").to_owned()));
                }
                Task::none()
            }
            other => self.review_answer(other),
        }
    }

    /// Makes a cloud copy named after the instance and links it as the owner's.
    fn create_cloud_copy(&mut self, instance: &Instance) -> Task<LodestoneAppMessage> {
        if self.cloud.start_job(&instance.id).is_none() {
            return Task::none();
        }
        self.instance_page.cloud_mut().set_job(Some(Job {
            label: lang::t("cloud.job.linking").to_owned(),
            fraction: None,
        }));
        let (tokens, id, name) = (self.lodestone.tokens(), instance.id.clone(), instance.name.clone());
        let instance_id = id.clone();
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                let created = api().create_instance(&token, &name).await.map_err(|error| Failure::from_api(&error))?;
                Ok(CloudLink::new(id, created.id, LinkRole::Owner, created.name, now()))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Linked {
                    instance_id: instance_id.clone(),
                    result,
                })
            },
        )
    }

    /// Links the instance to an existing cloud copy, with the role the account has on it.
    fn link_to(&mut self, instance: &Instance, cloud_id: u64) -> Task<LodestoneAppMessage> {
        if self.cloud.start_job(&instance.id).is_none() {
            return Task::none();
        }
        let (tokens, id) = (self.lodestone.tokens(), instance.id.clone());
        let instance_id = id.clone();
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                let remote = api().instance(&token, cloud_id).await.map_err(|error| Failure::from_api(&error))?;
                Ok(CloudLink::new(id, remote.id, LinkRole::from_api(remote.role), remote.name, now()))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Linked {
                    instance_id: instance_id.clone(),
                    result,
                })
            },
        )
    }

    /// Forgets the link. The instance's files and the cloud copy stay as they are.
    fn unlink(&mut self, instance_id: &str) -> Task<LodestoneAppMessage> {
        if self.cloud.busy(instance_id) {
            return Task::none();
        }
        self.cloud.forget(instance_id);
        let forget = match self.db.clone() {
            Some(db) => {
                let id = instance_id.to_owned();
                Task::perform(async move { db.forget_cloud_link(&id).await }, |result| {
                    LodestoneAppMessage::Cloud(Message::Saved(result))
                })
            }
            None => Task::none(),
        };
        Task::batch([forget, self.open_cloud_tab()])
    }

    /// Pushes the instance as a new version (the owner), or as a request (an editor), named by `kind`.
    pub(super) fn start_push(&mut self, instance: &Instance, kind: Kind) -> Task<LodestoneAppMessage> {
        let Some(link) = self.cloud.link(&instance.id).cloned() else {
            return Task::none();
        };
        let Some(cancel) = self.cloud.start_job(&instance.id) else {
            return Task::none();
        };
        let device_id = match self.lodestone.state() {
            AccountState::SignedIn { device, .. } => Some(device.id),
            _ => None,
        };
        let request = PushRequest {
            instance_dir: self.paths.instance(&instance.directory_name),
            target: Target {
                cloud_id: link.cloud_id,
                base_version_id: link.base_version_id,
                device_id,
                minecraft_version: instance.mc_version.clone(),
                loader: api_loader(instance.loader),
                loader_version: match instance.loader {
                    Loader::Vanilla => None,
                    _ => instance.loader_version.clone(),
                },
                message: None,
                kind,
            },
        };
        let tab = self.instance_page.cloud_mut();
        tab.set_notice(None);
        tab.set_job(Some(Job {
            label: lang::t("cloud.job.reading").to_owned(),
            fraction: None,
        }));
        let (progress_id, done_id) = (instance.id.clone(), instance.id.clone());
        Task::sip(
            push::push(request, self.lodestone.tokens(), cancel),
            move |progress| {
                LodestoneAppMessage::Cloud(Message::PushProgress {
                    instance_id: progress_id.clone(),
                    progress,
                })
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Pushed {
                    instance_id: done_id.clone(),
                    result: result.map(Box::new),
                })
            },
        )
    }

    fn pushed(&mut self, instance_id: &str, result: Result<Box<Committed>, push::PushError>) -> Task<LodestoneAppMessage> {
        self.cloud.end_job(instance_id);
        let on_screen = self.instance_page.instance().is_some_and(|shown| shown.id == instance_id);
        if on_screen {
            self.instance_page.cloud_mut().set_job(None);
        }
        match result.map(|committed| *committed) {
            Ok(Committed::Version { version }) => {
                if let Some(link) = self.cloud.link(instance_id) {
                    let synced = link.synced(version.id, now());
                    self.cloud.put(synced);
                }
                if on_screen {
                    self.instance_page
                        .cloud_mut()
                        .set_notice(Some(lang::t_with("cloud.pushed", &[("version", version.id.to_string().as_str())])));
                }
                let refresh = if on_screen { self.open_cloud_tab() } else { Task::none() };
                Task::batch([self.save_link(instance_id), refresh])
            }
            Ok(Committed::Request { change_request }) => {
                if on_screen {
                    let tab = self.instance_page.cloud_mut();
                    tab.close_proposal();
                    tab.set_notice(Some(lang::t_with("cloud.proposed", &[("id", change_request.id.to_string().as_str())])));
                }
                if on_screen { self.open_cloud_tab() } else { Task::none() }
            }
            Err(error) => {
                if on_screen {
                    self.instance_page.cloud_mut().set_notice(Some(push_text(&error)));
                }
                if error == push::PushError::SignedOut {
                    self.session_ended()
                } else {
                    Task::none()
                }
            }
        }
    }

    /// Sends the proposal form: a new request, or a new proposal for the request it names.
    fn submit_proposal(&mut self, instance: &Instance) -> Task<LodestoneAppMessage> {
        let Some(form) = self.instance_page.cloud_mut().proposal().cloned() else {
            return Task::none();
        };
        let title = form.title.trim().to_owned();
        let description = Some(form.description.trim().to_owned()).filter(|text| !text.is_empty());
        let kind = match form.update_of {
            None => Kind::Request { title, description },
            Some(request_id) => Kind::Update {
                request_id,
                title: Some(title),
                description,
            },
        };
        self.start_push(instance, kind)
    }

    /// Pulls the latest version. The instance is moved onto the version's game first when it runs another (roadmap 3.10).
    fn start_pull(&mut self, instance: &Instance) -> Task<LodestoneAppMessage> {
        if self.games.is_active(&instance.id) {
            self.instance_page.cloud_mut().set_notice(Some(lang::t("cloud.error.running").to_owned()));
            return Task::none();
        }
        let Some(latest) = self.cloud.remote(&instance.id).and_then(|remote| remote.latest_version.clone()) else {
            self.instance_page
                .cloud_mut()
                .set_notice(Some(lang::t("cloud.error.no_version").to_owned()));
            return Task::none();
        };
        let game = version_game(&latest);
        match game {
            Some(game) if !game.matches(instance) => self.switch_then_pull(instance, game, latest.id),
            _ => self.run_pull(instance, latest.id),
        }
    }

    /// Moves the instance onto `game`, then pulls `version_id` once it is there.
    fn switch_then_pull(&mut self, instance: &Instance, game: Game, version_id: u64) -> Task<LodestoneAppMessage> {
        let (Some(db), Some(_)) = (self.db.clone(), self.cloud.start_job(&instance.id)) else {
            return Task::none();
        };
        info!(
            "Moving instance {} onto Minecraft {} with {:?} before its pull",
            instance.id, game.minecraft_version, game.loader
        );
        let job = self.downloads.enqueue_reinstall(ReinstallJob {
            name: instance.name.clone(),
            mc_version: game.minecraft_version.clone(),
        });
        self.instance_page.cloud_mut().set_job(Some(Job {
            label: lang::t_with("cloud.job.game", &[("version", game.minecraft_version.as_str())]),
            fraction: None,
        }));
        let (id, paths, switching) = (instance.id.clone(), self.paths.clone(), instance.clone());
        Task::perform(
            async move { switch_game(paths, db, switching, game).await.map(Box::new) },
            move |result| {
                LodestoneAppMessage::Cloud(Message::GameReady {
                    instance_id: id.clone(),
                    version_id,
                    job,
                    result,
                })
            },
        )
    }

    fn game_ready(&mut self, instance_id: &str, version_id: u64, job: u64, result: Result<Box<Instance>, String>) -> Task<LodestoneAppMessage> {
        self.cloud.end_job(instance_id);
        match result {
            Ok(instance) => {
                self.downloads.finish(job, Ok(()));
                let reload = self.load_instances();
                Task::batch([reload, self.run_pull(&instance, version_id)])
            }
            Err(error) => {
                warn!("Instance {instance_id} could not move onto its cloud version's game: {error}");
                self.downloads.finish(job, Err(error.clone()));
                if self.instance_page.instance().is_some_and(|shown| shown.id == instance_id) {
                    let tab = self.instance_page.cloud_mut();
                    tab.set_job(None);
                    tab.set_notice(Some(lang::t_with("cloud.error.game", &[("error", error.as_str())])));
                }
                Task::none()
            }
        }
    }

    fn run_pull(&mut self, instance: &Instance, version_id: u64) -> Task<LodestoneAppMessage> {
        let Some(link) = self.cloud.link(&instance.id).cloned() else {
            return Task::none();
        };
        let Some(cancel) = self.cloud.start_job(&instance.id) else {
            return Task::none();
        };
        let request = PullRequest {
            instance_dir: self.paths.instance(&instance.directory_name),
            cloud_id: link.cloud_id,
            version_id: Some(version_id),
        };
        if self.instance_page.instance().is_some_and(|shown| shown.id == instance.id) {
            let tab = self.instance_page.cloud_mut();
            tab.set_notice(None);
            tab.set_job(Some(pull_job(PullProgress {
                stage: pull::Stage::Reading,
                done: 0,
                total: 0,
            })));
        }
        let (progress_id, done_id) = (instance.id.clone(), instance.id.clone());
        Task::sip(
            pull::pull(request, self.lodestone.tokens(), cancel),
            move |progress| {
                LodestoneAppMessage::Cloud(Message::PullProgress {
                    instance_id: progress_id.clone(),
                    progress,
                })
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Pulled {
                    instance_id: done_id.clone(),
                    result: result.map(Box::new),
                })
            },
        )
    }

    fn pulled(&mut self, instance_id: &str, result: Result<Box<pull::Pulled>, pull::PullError>) -> Task<LodestoneAppMessage> {
        self.cloud.end_job(instance_id);
        let on_screen = self.instance_page.instance().is_some_and(|shown| shown.id == instance_id);
        if on_screen {
            self.instance_page.cloud_mut().set_job(None);
        }
        match result {
            Ok(pulled) => {
                if let Some(link) = self.cloud.link(instance_id) {
                    let synced = link.synced(pulled.version.id, now());
                    self.cloud.put(synced);
                }
                let mut tasks = vec![self.save_link(instance_id)];
                if on_screen {
                    self.instance_page.cloud_mut().set_notice(Some(lang::t_with(
                        "cloud.pulled",
                        &[
                            ("version", pulled.version.id.to_string().as_str()),
                            ("written", pulled.written.to_string().as_str()),
                            ("removed", pulled.removed.to_string().as_str()),
                        ],
                    )));
                    tasks.push(self.rescan_mods());
                    tasks.push(self.open_cloud_tab());
                }
                Task::batch(tasks)
            }
            Err(error) => {
                if on_screen {
                    self.instance_page.cloud_mut().set_notice(Some(pull_text(&error)));
                }
                if error == pull::PullError::SignedOut {
                    self.session_ended()
                } else {
                    Task::none()
                }
            }
        }
    }

    /// Reads the linked cloud copy.
    pub(super) fn read_remote(&mut self, instance_id: &str, cloud_id: u64) -> Task<LodestoneAppMessage> {
        self.instance_page.cloud_mut().set_remote(Load::Loading);
        let (tokens, id) = (self.lodestone.tokens(), instance_id.to_owned());
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                api()
                    .instance(&token, cloud_id)
                    .await
                    .map(Box::new)
                    .map_err(|error| Failure::from_api(&error))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Remote {
                    instance_id: id.clone(),
                    result,
                })
            },
        )
    }

    /// Reads the cloud copies the account may link to.
    fn read_choices(&mut self, instance_id: &str) -> Task<LodestoneAppMessage> {
        self.instance_page.cloud_mut().set_choices(Load::Loading);
        let (tokens, id) = (self.lodestone.tokens(), instance_id.to_owned());
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                api().instances(&token).await.map_err(|error| Failure::from_api(&error))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Choices {
                    instance_id: id.clone(),
                    result,
                })
            },
        )
    }

    /// Keeps the link's name and role in step with what the API answered. True when either changed, so the link is saved.
    fn refresh_link_from(&mut self, instance_id: &str, name: String, role: LinkRole) -> bool {
        match self.cloud.link(instance_id) {
            Some(link) if link.name != name || link.role != role => {
                let updated = CloudLink { name, role, ..link.clone() };
                self.cloud.put(updated);
                true
            }
            _ => false,
        }
    }

    /// Writes the instance's link as the root holds it.
    pub(super) fn save_link(&self, instance_id: &str) -> Task<LodestoneAppMessage> {
        let (Some(db), Some(link)) = (self.db.clone(), self.cloud.link(instance_id).cloned()) else {
            return Task::none();
        };
        Task::perform(async move { db.save_cloud_link(&link).await }, |result| {
            LodestoneAppMessage::Cloud(Message::Saved(result))
        })
    }

    /// Shows a failed call on the tab, and ends the Lodestone session when the API ended it.
    pub(super) fn cloud_failed(&mut self, instance_id: &str, failure: &Failure) -> Task<LodestoneAppMessage> {
        if self.instance_page.instance().is_some_and(|shown| shown.id == instance_id) {
            let tab = self.instance_page.cloud_mut();
            tab.set_job(None);
            tab.set_notice(Some(failure.text()));
        }
        if *failure == Failure::SignedOut {
            self.session_ended()
        } else {
            Task::none()
        }
    }

    /// Tells the Lodestone account its session ended, so the card and the tab show it signed out.
    pub(super) fn session_ended(&mut self) -> Task<LodestoneAppMessage> {
        Task::done(LodestoneAppMessage::LodestoneAccount(lodestone_account::Message::SessionEnded))
    }
}

/// A client for the Lodestone API.
pub(super) fn api() -> lodestone_api::Client {
    lodestone_api::Client::new(lodestone_api::default_base_url(), lodestone_account::user_agent())
}

pub(super) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The result as the tab shows it.
pub(super) fn load<T>(result: Result<T, Failure>) -> Load<T> {
    match result {
        Ok(value) => Load::Ready(value),
        Err(failure) => Load::Failed(failure.text()),
    }
}

/// The loader in the API's form.
pub(super) fn api_loader(loader: Loader) -> ApiLoader {
    match loader {
        Loader::Vanilla => ApiLoader::Vanilla,
        Loader::Fabric => ApiLoader::Fabric,
        Loader::Forge => ApiLoader::Forge,
        Loader::Quilt => ApiLoader::Quilt,
        Loader::NeoForge => ApiLoader::NeoForge,
    }
}

/// The game a version runs, or `None` for a version written before versions named one.
pub fn version_game(version: &lodestone_api::model::VersionSummary) -> Option<Game> {
    let minecraft_version = version.minecraft_version.clone()?;
    let loader = Loader::from_db(version.loader.as_deref().unwrap_or("vanilla"));
    Some(Game {
        minecraft_version,
        loader,
        loader_version: match loader {
            Loader::Vanilla => None,
            _ => version.loader_version.clone(),
        },
    })
}

fn push_job(progress: PushProgress) -> Job {
    let label = match progress.stage {
        push::Stage::Hashing => lang::t("cloud.job.reading"),
        push::Stage::Uploading => lang::t("cloud.job.uploading"),
        push::Stage::Committing => lang::t("cloud.job.committing"),
    };
    Job {
        label: label.to_owned(),
        fraction: fraction(progress.done, progress.total),
    }
}

fn pull_job(progress: PullProgress) -> Job {
    let label = match progress.stage {
        pull::Stage::Reading => lang::t("cloud.job.reading"),
        pull::Stage::Downloading => lang::t("cloud.job.downloading"),
        pull::Stage::Applying => lang::t("cloud.job.applying"),
    };
    Job {
        label: label.to_owned(),
        fraction: fraction(progress.done, progress.total),
    }
}

fn fraction(done: u64, total: u64) -> Option<f32> {
    (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0))
}
