//! The game sessions as the root handles them: starting a game, or another run of one, the output and
//! exit each run reports, the controls that stop or restart them, the games a previous launcher left
//! running, and the state those leave in the database.

use std::collections::HashMap;
use std::process::ExitStatus;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use iced::{Task, window};
use lodestone_minecraft_authentication::Session;
use sipper::Sender as ProgressSender;
use sipper::{Sipper, sipper};
use tracing::{info, warn};

use super::auth::RefreshError;
use super::{Account, LodestoneAppMessage, LodestoneLauncher};
use crate::app::components::alert::Alert;
use crate::app::lang;
use crate::app::launch::GameMessage;
use crate::app::launch::games::{GameBar, GameView, LaunchStatus, Run, RunsPlace, pump};
use crate::app::launch::pidfile::{self, Record};
use crate::app::launch::prepare::{self, Prepared, Progress, QuickPlay, Request, SessionCheck, Target};
use crate::app::launch_settings::LaunchSettings;
use crate::app::pages::instance::Tab;
use crate::app::pages::library::instance::InstanceState;

/// How often the process of a reattached run is checked for its exit.
const WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// How often the playtime of the running games is checkpointed. A launcher that stops early keeps all but the last interval.
pub const CHECKPOINT_EVERY: Duration = Duration::from_secs(60);

impl LodestoneLauncher {
    /// Routes one game message.
    pub(super) fn game_message(&mut self, message: GameMessage) -> Task<LodestoneAppMessage> {
        match message {
            GameMessage::Launch(id) => self.launch_game(&id),
            GameMessage::LaunchNew(id) => self.launch_new_game(&id),
            GameMessage::Kill(id) => self.kill_game(&id),
            GameMessage::Restart(id) => self.restart_game(&id),
            GameMessage::KillRun(serial) => self.kill_run(serial),
            GameMessage::ConsoleRun(serial) => self.open_run_console(serial),
            GameMessage::ToggleRuns(place) => {
                self.runs_open.toggle(place);
                Task::none()
            }
            GameMessage::DismissRuns(place) => {
                self.runs_open.dismiss(place);
                Task::none()
            }
            GameMessage::Reattach(records) => self.reattach_games(records),
            GameMessage::Preparing { id, serial, progress } => {
                let Progress { fraction, .. } = progress;
                self.games.set_progress(&id, serial, fraction);
                Task::none()
            }
            GameMessage::Prepared { id, serial, result } => self.prepared_game(&id, serial, result),
            GameMessage::Output { serial, lines } => {
                for (stream, line) in lines {
                    self.games.push_output(serial, stream, line);
                }
                Task::none()
            }
            GameMessage::Exited { serial, status } => self.game_exited(serial, status),
            GameMessage::StreamEnded => Task::none(),
            GameMessage::Checkpoint => self.checkpoint(),
        }
    }

    /// Starts the game of `id`. While the instance has a run going, its console opens instead.
    pub(super) fn launch_game(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        if self.games.is_running(id) {
            return self.open_instance_page(id, Tab::Logs);
        }
        self.launch_new_game(id)
    }

    /// Starts another run of `id`, even while it has runs going. A preparation of the instance that
    /// is still under way is not started again.
    pub(super) fn launch_new_game(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        self.launch_run(id, None)
    }

    /// Starts another run of `id` quick playing into the world folder `folder`. A version that cannot quick
    /// play into a world starts the instance alone.
    pub(super) fn launch_world(&mut self, id: &str, folder: &str) -> Task<LodestoneAppMessage> {
        let quick_play = self
            .library
            .instance(id)
            .filter(|instance| prepare::supports_quick_play(&instance.mc_version))
            .map(|_| QuickPlay::World(folder.to_string()));
        self.launch_run(id, quick_play)
    }

    /// Starts a run of `id`, quick playing into `quick_play` when it is set. See [`Self::launch_new_game`].
    pub(super) fn launch_run(&mut self, id: &str, quick_play: Option<QuickPlay>) -> Task<LodestoneAppMessage> {
        if self.games.is_preparing(id) {
            return Task::none();
        }
        // An instance whose files an in-place update is writing cannot start until the update ends.
        if self.downloads.update_for_instance(id).is_some() {
            return self.alerts.show(Alert::warn(lang::t("pack_update.busy.working"))).discard();
        }
        if self.library.instance(id).is_none() || self.account.is_none() {
            warn!("Launch of {id} ignored: the instance is not loaded or nobody is signed in");
            return Task::none();
        }
        let serial = self.games.next_serial();
        self.begin_launch(id, serial, quick_play)
    }

    /// Starts the launch `serial` of `id` once its session is fresh. A Microsoft session close to
    /// expiry is refreshed first, one refresh at a time, and the launch waits for that refresh.
    fn begin_launch(&mut self, id: &str, serial: u64, quick_play: Option<QuickPlay>) -> Task<LodestoneAppMessage> {
        let Some(account) = self.account.clone() else {
            self.games.finish_preparing(id, serial);
            return Task::none();
        };
        match prepare::session_check(&account, prepare::unix_now()) {
            SessionCheck::Fresh => self.start_preparing(id, serial, quick_play),
            SessionCheck::SignInAgain => {
                self.games.finish_preparing(id, serial);
                warn!("Launching {id} failed: the Microsoft session needs a sign in");
                self.alerts
                    .show(Alert::error(lang::t_with("launch.failed", &[("error", lang::t("launch.sign_in_again"))])))
                    .discard()
            }
            SessionCheck::Refresh(token) => {
                // A refresh already running takes this launch among the ones waiting for it.
                self.games.wait_for_session(id, serial, quick_play);
                self.start_session_refresh(token)
            }
        }
    }

    /// Starts preparing the launch `serial` of `id` with the account signed in now.
    fn start_preparing(&mut self, id: &str, serial: u64, quick_play: Option<QuickPlay>) -> Task<LodestoneAppMessage> {
        let (Some(instance), Some(account)) = (self.library.instance(id), self.account.clone()) else {
            warn!("Launch of {id} ignored: the instance is not loaded or nobody is signed in");
            self.games.finish_preparing(id, serial);
            return Task::none();
        };
        let request = Request {
            paths: self.paths.clone(),
            target: Target {
                instance_id: instance.id.clone(),
                mc_version: instance.mc_version.clone(),
                loader: instance.loader,
                loader_version: instance.loader_version.clone(),
                version_id: instance.version_id.clone(),
                directory: self.paths.instance(&instance.directory_name),
                quick_play,
                settings: instance.settings.resolve(&self.settings_values.instance_defaults),
            },
            account,
        };
        info!("Preparing {} for launch", instance.name);
        let (progress_id, done_id) = (id.to_string(), id.to_string());
        let (task, abort) = Task::sip(
            prepare::prepare(request),
            move |progress| {
                LodestoneAppMessage::Game(GameMessage::Preparing {
                    id: progress_id.clone(),
                    serial,
                    progress,
                })
            },
            move |result| {
                LodestoneAppMessage::Game(GameMessage::Prepared {
                    id: done_id.clone(),
                    serial,
                    result: result.map(Box::new),
                })
            },
        )
        .abortable();
        self.games.begin(id, serial, abort);
        task
    }

    /// Applies the result of a Microsoft session refresh. The launches that waited for it start with
    /// the new session, or all fail with the reason when the refresh failed. The refresh that restores
    /// the sign-in at boot also fetches the restored profile's appearance, or reports why it failed.
    pub(super) fn session_refreshed(&mut self, result: Result<Session, RefreshError>) -> Task<LodestoneAppMessage> {
        let (spent, waiting) = self.games.finish_refresh();
        // The refresh applies only while the signed-in session still holds the token it spent.
        let current = spent.is_some_and(|token| self.signed_in_with_refresh_token(&token));
        let restoring = self.restoring.take();
        match result {
            Ok(session) => {
                let applied = current;
                let mut tasks = vec![if applied { self.keep_session(session) } else { Task::none() }];
                if applied && restoring.is_some() {
                    info!("Restored the Microsoft sign-in");
                    tasks.push(self.appearance_task());
                }
                for (id, serial, quick_play) in waiting {
                    if !self.games.is_preparing_with(&id, serial) {
                        // The launch was stopped while it waited.
                        continue;
                    }
                    tasks.push(if applied {
                        self.start_preparing(&id, serial, quick_play)
                    } else {
                        self.begin_launch(&id, serial, quick_play)
                    });
                }
                // A skin or cape change that waited for this refresh goes ahead with the new session.
                tasks.push(self.resume_profile_change(applied));
                Task::batch(tasks)
            }
            Err(error) => {
                warn!("Refreshing the Microsoft session failed: {}", error.message);
                let mut tasks = Vec::new();
                let mut failed = false;
                for (id, serial, _) in waiting {
                    failed |= self.games.finish_preparing(&id, serial);
                }
                if failed {
                    tasks.push(
                        self.alerts
                            .show(Alert::error(lang::t_with("launch.failed", &[("error", error.message.as_str())])))
                            .discard(),
                    );
                }
                let mut alerted = failed;
                if self.waiting_change.take().is_some() {
                    tasks.push(self.alerts.show(Alert::warn(lang::t("skins.sign_in_again"))).discard());
                    alerted = true;
                }
                if let Some(username) = restoring
                    && current
                {
                    tasks.push(self.restore_failed(username, error, alerted));
                }
                Task::batch(tasks)
            }
        }
    }

    /// Starts the single Microsoft session refresh, which spends `token`, unless one is already
    /// running; then the caller waits for that one. The result comes back as `SessionRefreshed`.
    pub(super) fn start_session_refresh(&mut self, token: String) -> Task<LodestoneAppMessage> {
        if !self.games.start_refresh(token.clone()) {
            return Task::none();
        }
        info!("Refreshing the Microsoft session");
        let auth = self.auth.clone();
        Task::perform(
            async move { auth.login_with_refresh_token(&token).await.map_err(RefreshError::from) },
            LodestoneAppMessage::SessionRefreshed,
        )
    }

    /// Whether the signed-in account is a Microsoft session holding `token` as its refresh token.
    fn signed_in_with_refresh_token(&self, token: &str) -> bool {
        matches!(&self.account, Some(Account::Microsoft { session }) if session.refresh_token.as_deref() == Some(token))
    }

    /// Stops every run of `id`, and its preparation if one is under way. A reattached run is killed
    /// off the UI thread, and its watcher reports the exit.
    pub(super) fn kill_game(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        info!("Stopping {id}");
        Task::batch(self.games.kill_instance(id).into_iter().map(kill_record))
    }

    /// Stops the run `serial`.
    fn kill_run(&mut self, serial: u64) -> Task<LodestoneAppMessage> {
        info!("Stopping run {serial}");
        match self.games.kill_run(serial) {
            Some(record) => kill_record(record),
            None => Task::none(),
        }
    }

    /// Stops every run of `id` and starts them again: each run is stopped, and a new run starts once
    /// it has exited. An instance with no run starts at once.
    pub(super) fn restart_game(&mut self, id: &str) -> Task<LodestoneAppMessage> {
        if self.games.is_running(id) {
            self.games.mark_restart(id);
            return self.kill_game(id);
        }
        Task::batch([self.kill_game(id), self.launch_game(id)])
    }

    /// Opens the instance page on the console of the run `serial`, and shuts the runs panels, since
    /// the page is what the user goes to next.
    fn open_run_console(&mut self, serial: u64) -> Task<LodestoneAppMessage> {
        let Some(id) = self.games.instance_of(serial).map(str::to_owned) else {
            return Task::none();
        };
        self.runs_open.dismiss(RunsPlace::Sidebar);
        self.runs_open.dismiss(RunsPlace::Titlebar);
        let open = self.open_instance_page(&id, Tab::Logs);
        self.instance_page.focus_console(Some(serial));
        open
    }

    /// Starts the game a finished preparation describes, and records that the instance is playing.
    /// A preparation that was aborted or replaced is dropped.
    fn prepared_game(&mut self, id: &str, serial: u64, result: Result<Box<Prepared>, String>) -> Task<LodestoneAppMessage> {
        if !self.games.finish_preparing(id, serial) {
            return Task::none();
        }
        let prepared = match result {
            Ok(prepared) => prepared,
            Err(error) => {
                warn!("Launching {id} failed: {error}");
                return self
                    .alerts
                    .show(Alert::error(lang::t_with("launch.failed", &[("error", error.as_str())])))
                    .discard();
            }
        };
        let mut process = match prepared.launcher.launch() {
            Ok(process) => process,
            Err(error) => {
                warn!("Launching {id} failed: {error}");
                return self
                    .alerts
                    .show(Alert::error(lang::t_with("launch.failed", &[("error", error.to_string().as_str())])))
                    .discard();
            }
        };
        let events = process.take_events();
        let started = Local::now();
        let activity = prepared.activity.clone();
        let pid = self.games.start(id, serial, process, started, activity.clone());
        info!("Started {id} as run {serial}");

        let instance = id.to_string();
        let record: Task<LodestoneAppMessage> = Task::future(async move {
            let recorded = tokio::task::spawn_blocking({
                let instance = instance.clone();
                move || pidfile::record_started(&instance, pid, started.timestamp(), activity)
            })
            .await;
            match recorded {
                Ok(Ok(())) => {}
                Ok(Err(error)) => warn!("Could not write the pid file of {instance}: {error}"),
                Err(error) => warn!("Could not write the pid file of {instance}: {error}"),
            }
        })
        .discard();
        // The window goes to the taskbar while the game plays, when the instance asks for that.
        let minimize = match self.id {
            Some(window) if self.launch_of(id).is_some_and(|settings| settings.hide_launcher) => window::minimize(window, true),
            _ => Task::none(),
        };
        Task::batch([
            self.record_game_state(id, InstanceState::Playing),
            record,
            self.record_launch(id, started),
            Task::sip(pump(serial, events), LodestoneAppMessage::Game, |()| {
                LodestoneAppMessage::Game(GameMessage::StreamEnded)
            }),
            minimize,
        ])
    }

    /// The launch settings the instance `id` resolves to now, when the library lists it.
    fn launch_of(&self, id: &str) -> Option<LaunchSettings> {
        self.library
            .instance(id)
            .map(|instance| instance.settings.resolve(&self.settings_values.instance_defaults))
    }

    /// Records that the run `serial` ended. Its playtime is added and its pid file removed. The
    /// instance goes idle once its last run has ended. A restart starts a new run, and an unexpected
    /// failure is reported. A reattached run's exit status is not known, so its end is never a failure.
    fn game_exited(&mut self, serial: u64, status: Option<ExitStatus>) -> Task<LodestoneAppMessage> {
        let Some(run) = self.games.take_running(serial) else {
            return Task::none();
        };
        let id = run.instance.clone();
        let killed = self.games.take_killed(serial);
        let restart = self.games.take_restart(serial);
        match status {
            Some(status) => info!("{id} run {serial} exited with code {:?}", status.code()),
            None => info!("{id} run {serial} stopped"),
        }
        // Only the time since the last checkpoint is still owed: the rest was credited as it went.
        let seconds = run.since.elapsed().as_secs().saturating_sub(run.credited);
        let mut tasks = vec![self.credit_game_time(&id, seconds), remove_pid_file(run.pid)];
        if let Some(log) = run.activity.clone() {
            tasks.push(self.ingest_activity(&id, log));
        }
        // The last run of an instance brings the window back when the instance hid it, and quits the launcher when
        // the instance asks for that. The quit waits for the tasks above, so the playtime and state are saved first.
        let mut quit = false;
        if !self.games.is_active(&id) {
            tasks.push(self.record_game_state(&id, InstanceState::Idle));
            if let Some(settings) = self.launch_of(&id) {
                if let Some(window) = self.id
                    && settings.hide_launcher
                {
                    tasks.push(window::minimize(window, false));
                }
                quit = settings.quit_after_exit && !restart;
            }
        }
        if let Some(status) = status
            && !killed
            && !status.success()
        {
            let code = status
                .code()
                .map_or_else(|| lang::t("launch.exit_by_signal").to_owned(), |code| code.to_string());
            // The crash is kept in the bell with the crash report the run left, when there is one. The alert that tells the
            // player of it offers that report.
            tasks.push(self.record_crash(&id, run.started, code));
        }
        if restart {
            tasks.push(Task::done(LodestoneAppMessage::Game(GameMessage::LaunchNew(id))));
        }
        let batch = Task::batch(tasks);
        if quit { batch.chain(self.exit_launcher()) } else { batch }
    }

    /// Attaches to the runs a previous launcher left running. Each instance with one is recorded as
    /// playing, every other instance the database still shows as playing goes idle, and then the
    /// library reloads.
    fn reattach_games(&mut self, records: Vec<Record>) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let mut tasks = Vec::new();
        let mut playing = Vec::new();
        // The run logs no live game is still writing are from runs that ended while no launcher watched. They are read now.
        let live: Vec<_> = records.iter().filter_map(|record| record.activity.clone()).collect();
        tasks.push(self.sweep_activity(live));
        for record in records {
            let started = DateTime::<Utc>::from_timestamp(record.started_at, 0).map_or_else(Local::now, |utc| utc.with_timezone(&Local));
            let id = record.instance.clone();
            info!("Reattached to {id}: its game runs as pid {}", record.pid);
            let serial = self.games.attach(record.clone(), started);
            tasks.push(Task::sip(watch_game(serial, record), LodestoneAppMessage::Game, |()| {
                LodestoneAppMessage::Game(GameMessage::StreamEnded)
            }));
            playing.push(id);
        }
        let states = Task::future(async move {
            if let Err(error) = db.reset_playing().await {
                warn!("Could not reset the play states: {error}");
            }
            for id in playing {
                if let Err(error) = db.set_state(&id, InstanceState::Playing).await {
                    warn!("Could not record the state of {id}: {error}");
                }
            }
        })
        .discard()
        .chain(self.load_instances());
        tasks.push(states);
        Task::batch(tasks)
    }

    /// Sends `make` for the instance the page shows, when one is shown.
    pub(super) fn current_game(&mut self, make: fn(String) -> GameMessage) -> Task<LodestoneAppMessage> {
        match self.instance_page.instance().map(|instance| instance.id.clone()) {
            Some(id) => self.game_message(make(id)),
            None => Task::none(),
        }
    }

    /// What the instance page needs for the instance it shows: its status, and the console of the run it
    /// shows (the one the runs panel opened, else the newest).
    pub(super) fn page_game_view(&self) -> GameView<'_> {
        match self.instance_page.instance() {
            Some(instance) => {
                let run = self
                    .instance_page
                    .focused_run()
                    .filter(|serial| self.games.instance_of(*serial) == Some(instance.id.as_str()))
                    .or_else(|| self.games.newest_run(&instance.id));
                GameView {
                    status: self.games.status(&instance.id),
                    console: run.and_then(|serial| self.games.console(serial)),
                }
            }
            None => GameView {
                status: LaunchStatus::Idle,
                console: None,
            },
        }
    }

    /// The game controls' state: every running game with the name it goes by.
    pub(super) fn game_bar(&self) -> GameBar {
        let runs = self.games.runs();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for &(_, instance) in &runs {
            *counts.entry(instance).or_default() += 1;
        }
        let mut numbered: HashMap<&str, usize> = HashMap::new();
        let runs = runs
            .iter()
            .map(|&(serial, instance)| {
                let name = self.instance_name(instance);
                let name = if counts[instance] > 1 {
                    let number = numbered.entry(instance).or_default();
                    *number += 1;
                    format!("{name} ({number})")
                } else {
                    name
                };
                Run {
                    serial,
                    instance: instance.to_string(),
                    name,
                }
            })
            .collect();
        GameBar { runs }
    }

    /// The name of the instance `id`. The id stands in for the name when the library no longer lists it.
    fn instance_name(&self, id: &str) -> String {
        self.library.instance_name(id).unwrap_or(id).to_string()
    }

    /// Writes the state of the instance `id`, then reloads the library so the cards show it.
    fn record_game_state(&mut self, id: &str, state: InstanceState) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let id = id.to_string();
        Task::future(async move {
            if let Err(error) = db.set_state(&id, state).await {
                warn!("Could not record the state of {id}: {error}");
            }
        })
        .discard()
        .chain(self.load_instances())
    }

    /// Records that a run of the instance `id` started, so the instance is last played from its launch and not only from its
    /// exit. The library reloads so the cards show it.
    fn record_launch(&mut self, id: &str, started: DateTime<Local>) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let id = id.to_string();
        Task::future(async move {
            if let Err(error) = db.record_launch(&id, started).await {
                warn!("Could not record the launch of {id}: {error}");
            }
        })
        .discard()
        .chain(self.load_instances())
    }

    /// Adds `seconds` of play to the instance `id`, then reloads the library so the cards show the new total. A run that ends
    /// owes only the time since its last checkpoint.
    fn credit_game_time(&mut self, id: &str, seconds: u64) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let id = id.to_string();
        Task::future(async move {
            if let Err(error) = db.credit_playtime(&id, seconds).await {
                warn!("Could not record the playtime of {id}: {error}");
            }
        })
        .discard()
        .chain(self.load_instances())
    }

    /// The playtime checkpoint: each run that is still going is credited the time since its last credit. The credit is saved
    /// into its pid file too, so a launcher that attaches to the run later does not count it twice.
    fn checkpoint(&mut self) -> Task<LodestoneAppMessage> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let credits = self.games.take_credits();
        Task::batch(credits.into_iter().map(|credit| {
            let db = db.clone();
            Task::future(async move {
                if let Err(error) = db.credit_playtime(&credit.instance, credit.seconds).await {
                    warn!("Could not record the playtime of {}: {error}", credit.instance);
                }
                let pid = credit.pid;
                let credited = credit.credited;
                if let Err(error) = tokio::task::spawn_blocking(move || pidfile::set_credited(pid, credited)).await {
                    warn!("Could not save the playtime of game {pid}: {error}");
                }
            })
            .discard()
        }))
    }

    /// The window was asked to close. With no game running the launcher exits. A running game is not watched once the launcher
    /// has gone, so the launcher asks first, and the answer comes back as `CloseAnswered`.
    pub(super) fn close_requested(&mut self) -> Task<LodestoneAppMessage> {
        // Unsaved changes in the Files tab's editor are asked about before anything else.
        if let Some(ask) = self.unsaved_guard(crate::app::file_actions::Leaving::CloseWindow) {
            return ask;
        }
        if !self.games.any_running() {
            return self.exit_launcher();
        }
        self.alerts
            .show(Alert::warn(lang::t("games.close.message")).title(lang::t("games.close.title")).yes_no())
            .map(LodestoneAppMessage::CloseAnswered)
    }

    /// The answer to "close the launcher while a game runs?". Yes first credits the time the running games have run since their
    /// last checkpoint, so it is saved before the launcher exits. The games carry on without the launcher.
    pub(super) fn close_answered(&mut self, close: bool) -> Task<LodestoneAppMessage> {
        if !close {
            return Task::none();
        }
        self.checkpoint().chain(self.exit_launcher())
    }

    /// Keeps a Microsoft session that a refresh produced, and the refresh token it carries, so the
    /// next launch and the next start of the launcher use them.
    fn keep_session(&mut self, session: Session) -> Task<LodestoneAppMessage> {
        let save = match &session.refresh_token {
            Some(refresh_token) => {
                self.credentials
                    .add_and_make_primary(crate::app::storage::StoredAccount::Microsoft(crate::app::storage::StoredMicrosoft {
                        refresh_token: refresh_token.clone(),
                        username: session.profile.name.clone(),
                        uuid: Some(session.profile.id.clone()),
                    }));
                self.save_credentials()
            }
            None => Task::none(),
        };
        self.account = Some(Account::Microsoft { session });
        save
    }
}

/// Kills a reattached run's process off the UI thread. Its exit is then seen by its watcher.
fn kill_record(record: Record) -> Task<LodestoneAppMessage> {
    Task::future(async move {
        match tokio::task::spawn_blocking(move || pidfile::kill(&record)).await {
            Ok(true) => {}
            Ok(false) => info!("The game was already gone when it was stopped"),
            Err(error) => warn!("Could not stop a reattached game: {error}"),
        }
    })
    .discard()
}

/// Deletes the pid file of the game with process id `pid`, off the UI thread.
fn remove_pid_file(pid: u32) -> Task<LodestoneAppMessage> {
    Task::future(async move {
        if let Err(error) = tokio::task::spawn_blocking(move || pidfile::remove(pid)).await {
            warn!("Could not remove a pid file: {error}");
        }
    })
    .discard()
}

/// Watches the process of a reattached run until it is gone. The process is all there is to watch,
/// so the run's end is reported with no exit status.
fn watch_game(serial: u64, record: Record) -> impl Sipper<(), GameMessage> {
    sipper(move |mut progress: ProgressSender<GameMessage>| async move {
        loop {
            tokio::time::sleep(WATCH_INTERVAL).await;
            let check = record.clone();
            let alive = tokio::task::spawn_blocking(move || pidfile::Processes::new().is_game(&check))
                .await
                .unwrap_or(false);
            if !alive {
                progress.send(GameMessage::Exited { serial, status: None }).await;
                return;
            }
        }
    })
}
