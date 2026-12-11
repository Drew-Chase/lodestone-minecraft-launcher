//! The game sessions the launcher tracks. An instance is being prepared, or it has one or more runs:
//! each run is one game process, with its own console. The store also holds the Microsoft session
//! refresh that launches wait for, and which runs the title bar and sidebar show.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use iced::Task;
use iced::task::Handle;
use lodestone_launch::{GameProcess, LaunchEvent, LogStream};
use sipper::Sender as ProgressSender;
use sipper::{Sipper, sipper};

use super::GameMessage;
use super::output::OutputReader;
use super::pidfile::Record;
use super::prepare::QuickPlay;
use crate::app::pages::instance::logs::{LogLevel, LogLine, MAX_LINES};

/// What an instance's controls show for its game.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum LaunchStatus {
    #[default]
    Idle,
    /// Files are being checked and fetched; the fraction is `None` until the first count lands.
    Preparing(Option<f32>),
    Running,
}

/// The process behind one run.
#[derive(Debug)]
pub enum Process {
    /// A run this launcher started. Its output and its exit come through the pipes it holds.
    Launched(GameProcess),
    /// A run a previous launcher started, found again through its pid file. That launcher held its
    /// output pipes and its exit status, so only the process is watched.
    Reattached(Record),
}

/// One game process that is running and has not yet been seen to exit.
#[derive(Debug)]
pub struct Running {
    pub instance: String,
    pub pid: u32,
    pub process: Process,
    pub started: DateTime<Local>,
    pub since: Instant,
    /// The seconds of this run already added to its instance's playtime.
    pub credited: u64,
    /// The log the activity agent writes, when the run is monitored. It is read once the run ends.
    pub activity: Option<PathBuf>,
}

/// The playtime a run has earned since it was last credited, for a checkpoint to add to its instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub instance: String,
    pub pid: u32,
    /// The seconds the run has earned since its last credit.
    pub seconds: u64,
    /// The seconds the run has been credited in all, once this credit lands.
    pub credited: u64,
}

/// One preparation that has not finished yet.
struct Preparing {
    serial: u64,
    fraction: Option<f32>,
    abort: Handle,
}

/// One running game as the runs panel names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Identifies the run, for the buttons that act on it.
    pub serial: u64,
    /// The id of the instance the run belongs to, which the button on its row starts again.
    pub instance: String,
    /// The instance's name, with the run's number when the instance has more than one run.
    pub name: String,
}

/// What the game controls show: every running game, oldest first.
#[derive(Debug, Clone, Default)]
pub struct GameBar {
    pub runs: Vec<Run>,
}

/// What the instance page needs to draw an instance's game.
#[derive(Debug, Clone)]
pub struct GameView<'a> {
    pub status: LaunchStatus,
    /// The console lines of the run the page shows, when there are any.
    pub console: Option<&'a VecDeque<LogLine>>,
}

/// Where a runs panel is: beside the sidebar's indicator, or under the Windows title bar's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunsPlace {
    Sidebar,
    Titlebar,
}

/// Which runs panels are open. Each place keeps its own, so the two can be open together.
#[derive(Debug, Clone, Copy, Default)]
pub struct RunsOpen {
    sidebar: bool,
    titlebar: bool,
}

impl RunsOpen {
    /// Whether the panel at `place` is open.
    pub fn is_open(self, place: RunsPlace) -> bool {
        match place {
            RunsPlace::Sidebar => self.sidebar,
            RunsPlace::Titlebar => self.titlebar,
        }
    }

    /// Opens the panel at `place` when it is shut, and shuts it when it is open.
    pub fn toggle(&mut self, place: RunsPlace) {
        let open = self.slot(place);
        *open = !*open;
    }

    /// Shuts the panel at `place`.
    pub fn dismiss(&mut self, place: RunsPlace) {
        *self.slot(place) = false;
    }

    fn slot(&mut self, place: RunsPlace) -> &mut bool {
        match place {
            RunsPlace::Sidebar => &mut self.sidebar,
            RunsPlace::Titlebar => &mut self.titlebar,
        }
    }
}

/// A launch waiting for a session refresh: its instance id, its serial, and the world it quick plays into.
type WaitingLaunch = (String, u64, Option<QuickPlay>);

/// A Microsoft session refresh in flight: the refresh token it spends, and the launches waiting
/// for it. A refresh token is good for one use, so every launch that needs an account's refresh shares one.
#[derive(Debug, Default)]
struct Refresh {
    /// The refresh token being spent, while a refresh runs.
    token: Option<String>,
    /// The launches waiting for the refresh, in the order they asked.
    waiting: Vec<WaitingLaunch>,
}

/// The launcher's game sessions.
#[derive(Default)]
pub struct Games {
    /// The preparation of each instance, at most one at a time.
    preparing: HashMap<String, Preparing>,
    /// Every run, keyed by its serial.
    running: HashMap<u64, Running>,
    /// The runs to start again once they exit.
    restarting: HashSet<u64>,
    /// The runs the user stopped, so their exit is not reported as a failure.
    killed: HashSet<u64>,
    /// The console of each run this launcher started.
    console: HashMap<u64, VecDeque<LogLine>>,
    /// Reads the standard output of each run into its console rows, so an event shows once it has arrived whole.
    output: HashMap<u64, OutputReader>,
    /// The Microsoft session refresh in flight for each account (keyed by `prepare::account_key`), and the launches that
    /// wait for it. Accounts refresh independently, and one account never has two refreshes at once.
    refreshes: HashMap<String, Refresh>,
    serial: u64,
}

impl Games {
    /// A number no earlier launch has used, so a late message from one can be told apart. A run
    /// takes the serial of the preparation it came from.
    pub fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    /// Records a preparation that has started, with the handle that aborts it.
    pub fn begin(&mut self, instance: &str, serial: u64, abort: Handle) {
        self.preparing.insert(
            instance.to_string(),
            Preparing {
                serial,
                fraction: None,
                abort,
            },
        );
    }

    /// Records a launch that waits for the session refresh of `account` before it prepares. It shows as
    /// preparing, so a second press does not start it again, and it has nothing to abort until then.
    pub fn wait_for_session(&mut self, account: &str, instance: &str, serial: u64, quick_play: Option<QuickPlay>) {
        let (_task, abort) = Task::<()>::none().abortable();
        self.begin(instance, serial, abort);
        self.refreshes
            .entry(account.to_string())
            .or_default()
            .waiting
            .push((instance.to_string(), serial, quick_play));
    }

    /// Starts a session refresh of `account` that spends `token`, unless one is already running for that account.
    /// Returns whether this call started it.
    pub fn start_refresh(&mut self, account: &str, token: String) -> bool {
        let refresh = self.refreshes.entry(account.to_string()).or_default();
        if refresh.token.is_some() {
            return false;
        }
        refresh.token = Some(token);
        true
    }

    /// Ends the refresh of `account` in flight. Returns the refresh token it spent and the launches that waited for it.
    pub fn finish_refresh(&mut self, account: &str) -> (Option<String>, Vec<WaitingLaunch>) {
        self.refreshes
            .remove(account)
            .map(|refresh| (refresh.token, refresh.waiting))
            .unwrap_or_default()
    }

    /// Whether the launch `serial` of `instance` is still the one being prepared, so it has not been
    /// stopped or replaced since it was recorded.
    pub fn is_preparing_with(&self, instance: &str, serial: u64) -> bool {
        self.preparing.get(instance).is_some_and(|preparing| preparing.serial == serial)
    }

    /// Whether `instance` is being prepared.
    /// Whether any instance is preparing a launch, which downloads the files it needs.
    pub fn any_preparing(&self) -> bool {
        !self.preparing.is_empty()
    }

    pub fn is_preparing(&self, instance: &str) -> bool {
        self.preparing.contains_key(instance)
    }

    /// Records the fraction a preparation has reached, when it is still the current one.
    pub fn set_progress(&mut self, instance: &str, serial: u64, fraction: Option<f32>) {
        if let Some(preparing) = self.preparing.get_mut(instance).filter(|preparing| preparing.serial == serial) {
            preparing.fraction = fraction;
        }
    }

    /// Ends a preparation. Returns `false` when it was aborted or replaced, so its result is stale.
    pub fn finish_preparing(&mut self, instance: &str, serial: u64) -> bool {
        match self.preparing.get(instance) {
            Some(preparing) if preparing.serial == serial => {
                self.preparing.remove(instance);
                true
            }
            _ => false,
        }
    }

    /// Records a run the process has started, under the preparation's `serial`, and clears its
    /// console. Returns the process id.
    pub fn start(&mut self, instance: &str, serial: u64, process: GameProcess, started: DateTime<Local>, activity: Option<PathBuf>) -> u32 {
        let pid = process.id();
        self.console.insert(serial, VecDeque::new());
        self.running.insert(
            serial,
            Running {
                instance: instance.to_string(),
                pid,
                process: Process::Launched(process),
                started,
                since: Instant::now(),
                credited: 0,
                activity,
            },
        );
        pid
    }

    /// Records a run a previous launcher started and this one found still running. Its output and
    /// exit are not followed; only its process is watched. Returns the serial its exit is reported under.
    pub fn attach(&mut self, record: Record, started: DateTime<Local>) -> u64 {
        let serial = self.next_serial();
        let elapsed = (Local::now() - started).to_std().unwrap_or_default();
        let since = Instant::now().checked_sub(elapsed).unwrap_or_else(Instant::now);
        self.running.insert(
            serial,
            Running {
                instance: record.instance.clone(),
                pid: record.pid,
                credited: record.credited_seconds,
                activity: record.activity.clone(),
                process: Process::Reattached(record),
                started,
                since,
            },
        );
        serial
    }

    /// Whether any game has a run going, in any instance. A preparation is not a run yet.
    pub fn any_running(&self) -> bool {
        !self.running.is_empty()
    }

    /// Takes the playtime each run has earned since its last credit, and marks it credited. A launched run whose process has
    /// already exited is skipped, because its exit credits the rest. A reattached run is not polled here: its watcher reports
    /// the exit within seconds.
    pub fn take_credits(&mut self) -> Vec<Credit> {
        let mut credits = Vec::new();
        for run in self.running.values_mut() {
            if let Process::Launched(process) = &mut run.process
                && !matches!(process.try_wait(), Ok(None))
            {
                continue;
            }
            let total = run.since.elapsed().as_secs();
            let seconds = total.saturating_sub(run.credited);
            if seconds > 0 {
                run.credited = total;
                credits.push(Credit {
                    instance: run.instance.clone(),
                    pid: run.pid,
                    seconds,
                    credited: total,
                });
            }
        }
        credits
    }

    /// Takes the run `serial` once its exit arrives.
    pub fn take_running(&mut self, serial: u64) -> Option<Running> {
        self.output.remove(&serial);
        self.running.remove(&serial)
    }

    /// Adds the console rows a line the run `serial` wrote makes, when it is still running. Standard output is read as the
    /// game's log (see [`OutputReader`]), and standard error is shown as error lines.
    pub fn push_output(&mut self, serial: u64, stream: LogStream, line: String) {
        if !self.running.contains_key(&serial) {
            return;
        }
        let rows = match stream {
            LogStream::Stdout => self.output.entry(serial).or_default().push(line),
            LogStream::Stderr => vec![LogLine {
                time: Local::now().format("%H:%M:%S").to_string(),
                level: LogLevel::Error,
                message: line,
            }],
        };
        let log = self.console.entry(serial).or_default();
        for row in rows {
            if log.len() == MAX_LINES {
                log.pop_front();
            }
            log.push_back(row);
        }
    }

    /// The status of `instance`: running while any of its runs goes, otherwise preparing or idle.
    pub fn status(&self, instance: &str) -> LaunchStatus {
        if self.is_running(instance) {
            LaunchStatus::Running
        } else if let Some(preparing) = self.preparing.get(instance) {
            LaunchStatus::Preparing(preparing.fraction)
        } else {
            LaunchStatus::Idle
        }
    }

    /// Whether `instance` has at least one run going.
    pub fn is_running(&self, instance: &str) -> bool {
        self.running.values().any(|running| running.instance == instance)
    }

    /// Whether `instance` is being prepared or has a run going.
    pub fn is_active(&self, instance: &str) -> bool {
        self.is_running(instance) || self.is_preparing(instance)
    }

    /// Whether any game is being prepared or has a run going, in any instance.
    pub fn any_active(&self) -> bool {
        !self.running.is_empty() || !self.preparing.is_empty()
    }

    /// The instance a run belongs to.
    pub fn instance_of(&self, serial: u64) -> Option<&str> {
        self.running.get(&serial).map(|running| running.instance.as_str())
    }

    /// Every run, oldest first, with its instance.
    pub fn runs(&self) -> Vec<(u64, &str)> {
        let mut runs: Vec<(DateTime<Local>, u64, &str)> = self
            .running
            .iter()
            .map(|(serial, running)| (running.started, *serial, running.instance.as_str()))
            .collect();
        runs.sort();
        runs.into_iter().map(|(_, serial, instance)| (serial, instance)).collect()
    }

    /// The most recently started run of `instance`.
    pub fn newest_run(&self, instance: &str) -> Option<u64> {
        self.running
            .iter()
            .filter(|(_, running)| running.instance == instance)
            .max_by_key(|(serial, running)| (running.started, **serial))
            .map(|(serial, _)| *serial)
    }

    /// The console lines of the run `serial`, while it runs and this launcher started it. Once a
    /// run exits, its log file is the record; a reattached run has no output of its own to show.
    pub fn console(&self, serial: u64) -> Option<&VecDeque<LogLine>> {
        match self.running.get(&serial) {
            Some(Running {
                process: Process::Launched(_),
                ..
            }) => self.console.get(&serial),
            _ => None,
        }
    }

    /// Stops `instance`: aborts its preparation, and kills every run of it. A kill is not reported
    /// as a failure. A reattached run is not this launcher's child, so its record comes back for the
    /// caller to kill, off the UI thread.
    pub fn kill_instance(&mut self, instance: &str) -> Vec<Record> {
        if let Some(preparing) = self.preparing.remove(instance) {
            preparing.abort.abort();
        }
        let serials: Vec<u64> = self
            .running
            .iter()
            .filter(|(_, running)| running.instance == instance)
            .map(|(serial, _)| *serial)
            .collect();
        serials.into_iter().filter_map(|serial| self.kill_run(serial)).collect()
    }

    /// Stops the run `serial`. Its record comes back when it is a reattached run, for the caller to
    /// kill off the UI thread.
    pub fn kill_run(&mut self, serial: u64) -> Option<Record> {
        let running = self.running.get_mut(&serial)?;
        self.killed.insert(serial);
        match &mut running.process {
            Process::Launched(process) => {
                if let Err(error) = process.kill() {
                    tracing::warn!("could not kill the game run {serial}: {error}");
                }
                None
            }
            Process::Reattached(record) => Some(record.clone()),
        }
    }

    /// Marks every run of `instance` to start again once it exits.
    pub fn mark_restart(&mut self, instance: &str) {
        let serials: Vec<u64> = self
            .running
            .iter()
            .filter(|(_, running)| running.instance == instance)
            .map(|(serial, _)| *serial)
            .collect();
        self.restarting.extend(serials);
    }

    /// Whether the run `serial` was marked to start again, which clears the mark.
    pub fn take_restart(&mut self, serial: u64) -> bool {
        self.restarting.remove(&serial)
    }

    /// Whether the user stopped the run `serial`, which clears the mark.
    pub fn take_killed(&mut self, serial: u64) -> bool {
        self.killed.remove(&serial)
    }
}

/// The events the bridge from the game's output thread holds. A full bridge stops that thread reading the game's pipes, so
/// a slow window slows the game's output rather than growing the launcher's memory.
const BRIDGE: usize = 1024;

/// How long output is gathered after the first line, so a burst of lines reaches the window as one message.
const GATHER: Duration = Duration::from_millis(16);

/// The most lines one message carries.
const BATCH: usize = 256;

/// The lines of one run's output, as they arrive, then its exit. It ends after the exit.
pub fn pump(serial: u64, events: Receiver<LaunchEvent>) -> impl Sipper<(), GameMessage> {
    sipper(move |mut progress: ProgressSender<GameMessage>| async move {
        let (sender, mut received) = tokio::sync::mpsc::channel::<LaunchEvent>(BRIDGE);
        std::thread::spawn(move || {
            for event in events {
                if sender.blocking_send(event).is_err() {
                    break;
                }
            }
        });
        while let Some(first) = received.recv().await {
            tokio::time::sleep(GATHER).await;
            let mut batch = vec![first];
            while batch.len() < BATCH {
                match received.try_recv() {
                    Ok(event) => batch.push(event),
                    Err(_) => break,
                }
            }
            // The lines before an exit go out first, so the exit always follows the last line.
            let mut lines = Vec::with_capacity(batch.len());
            let mut exit = None;
            for event in batch {
                match event {
                    LaunchEvent::Log { stream, line } => lines.push((stream, line)),
                    LaunchEvent::Exited { status } => {
                        exit = Some(status);
                        break;
                    }
                }
            }
            if !lines.is_empty() {
                progress.send(GameMessage::Output { serial, lines }).await;
            }
            if let Some(status) = exit {
                progress
                    .send(GameMessage::Exited {
                        serial,
                        status: Some(status),
                    })
                    .await;
                return;
            }
        }
    })
}

#[cfg(test)]
#[path = "../../../tests/app/launch/games.rs"]
mod tests;
