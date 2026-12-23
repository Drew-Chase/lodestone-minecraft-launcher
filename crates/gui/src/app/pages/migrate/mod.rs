//! The migration wizard: a full page that moves an instance and its mods onto another Minecraft version. The steps are Target, Mods,
//! Review and Update. The root loads the lists, scans the mods and queues the job; this page holds what each step shows and the rules
//! that say when a step can continue.

mod mods;
mod review;
mod run;
mod target;

use std::collections::BTreeMap;

use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Background, Border, Element, Fill, Padding, Size};
use lodestone_loaders::LoaderVersion;

use crate::app::components::stepper::stepper;
use crate::app::components::typography;
use crate::app::downloads::Job;
use crate::app::install::catalog::VersionEntry;
use crate::app::install::game::Game;
use crate::app::install::migrate::plan::{Changes, Choice, Group, Scan};
use crate::app::lang;
use crate::app::pages::library::instance::{Instance, Loader};
use crate::app::theme::{color, fonts};

/// The page's margin either side.
const MARGIN: f32 = 32.0;
/// The widest the column of the Target, Review and Update steps grows.
const COLUMN_WIDTH: f32 = 760.0;

/// The labels of the stepper, in order.
fn steps() -> [&'static str; 4] {
    [
        lang::t("migrate.step.target"),
        lang::t("migrate.step.mods"),
        lang::t("migrate.step.review"),
        lang::t("migrate.step.run"),
    ]
}

/// The steps the wizard goes through, in order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Target,
    Mods,
    Review,
    Run,
}

/// Something the wizard asked for.
#[derive(Debug, Clone, Default)]
pub enum Load<T> {
    #[default]
    Loading,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(value) => Some(value),
            Load::Loading | Load::Failed(_) => None,
        }
    }
}

impl<T> From<Result<T, String>> for Load<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(value) => Load::Ready(value),
            Err(error) => Load::Failed(error),
        }
    }
}

/// The groups the Mods step lists, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Undecided,
    Blocked,
    Declares,
    Ready,
    /// Mods that are switched off and have no release, which stay as they are.
    Off,
}

impl Section {
    pub const ALL: [Section; 5] = [Section::Undecided, Section::Blocked, Section::Declares, Section::Ready, Section::Off];

    /// The section a mod is listed in.
    fn of(found: &crate::app::install::migrate::plan::Found) -> Self {
        match found.group {
            Group::Ready => Section::Ready,
            _ if !found.file.enabled => Section::Off,
            Group::Declares => Section::Declares,
            Group::Blocked => Section::Blocked,
            Group::Undecided(_) => Section::Undecided,
        }
    }

    fn is_problem(self) -> bool {
        matches!(self, Section::Undecided | Section::Blocked)
    }
}

/// How a migration ended.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// It went through, with how many mods it updated, added and switched off.
    Done {
        updated: usize,
        added: usize,
        disabled: usize,
    },
    Failed(String),
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Leaves the wizard. A migration that runs keeps running.
    Leave,
    VersionsLoaded(Result<Vec<VersionEntry>, String>),
    WorldsCounted(usize),
    Snapshots(bool),
    Version(String),
    BuildsLoaded {
        minecraft: String,
        result: Result<Vec<LoaderVersion>, String>,
    },
    Build(String),
    /// Goes to the next step.
    Next,
    /// Goes back a step.
    Previous,
    /// Asks for whatever failed to load again.
    Retry,
    Scanned {
        generation: u64,
        result: Result<Box<Scan>, String>,
    },
    ProblemsOnly(bool),
    Choose {
        file: String,
        choice: Choice,
    },
    /// Sets every mod of a section.
    ChooseAll {
        section: Section,
        choice: Choice,
    },
    BackUp(bool),
    /// The user accepts migrating without a backup.
    Acknowledge(bool),
    /// Stops the migration that runs. The root asks first.
    CancelJob,
    Play,
    OpenInstance,
}

/// The wizard's state. An empty one has no instance.
#[derive(Debug, Default)]
pub struct State {
    pub instance: Option<Instance>,
    pub step: Step,
    versions: Load<Vec<VersionEntry>>,
    snapshots: bool,
    version: Option<String>,
    builds: Load<Vec<LoaderVersion>>,
    build: Option<String>,
    scan: Load<Scan>,
    /// The game the scan was made for. The scan is kept while the target stays the same.
    scanned: Option<Game>,
    /// Names the scan in flight, so an answer to an older one is dropped.
    pub generation: u64,
    choices: BTreeMap<String, Choice>,
    problems_only: bool,
    worlds: usize,
    backup: bool,
    acknowledged: bool,
    /// Set while the instance follows the latest version: the version that is, or `None` inside when it is not known.
    followed: Option<Option<String>>,
    /// The migration's job in the download queue, once it is queued.
    pub job: Option<u64>,
    pub outcome: Option<Outcome>,
}

impl State {
    /// The wizard for `instance`. `version` is the Minecraft version it opens on, when one was picked before it opened.
    pub fn new(instance: Instance, version: Option<String>, generation: u64) -> Self {
        Self {
            snapshots: instance.settings.snapshots,
            instance: Some(instance),
            version,
            generation,
            backup: true,
            ..Self::default()
        }
    }

    /// Takes Mojang's versions. The newest release is picked when none was, and a snapshot picked before shows the snapshots.
    pub fn set_versions(&mut self, result: Result<Vec<VersionEntry>, String>) {
        if let Ok(versions) = &result {
            match &self.version {
                Some(picked) => self.snapshots |= versions.iter().any(|version| version.snapshot && version.id == *picked),
                None => self.version = versions.iter().find(|version| !version.snapshot).map(|version| version.id.clone()),
            }
        }
        self.versions = result.into();
    }

    pub fn versions_failed(&self) -> bool {
        matches!(self.versions, Load::Failed(_))
    }

    pub fn retry_versions(&mut self) {
        self.versions = Load::Loading;
    }

    pub fn set_followed(&mut self, followed: Option<Option<String>>) {
        self.followed = followed;
    }

    /// Whether moving to the target ends following the latest version.
    fn ends_follow(&self) -> bool {
        self.followed.as_ref().is_some_and(|latest| *latest != self.version)
    }

    pub fn pick_build(&mut self, build: String) {
        self.build = Some(build);
    }

    pub fn scan(&self) -> Option<&Scan> {
        self.scan.ready()
    }

    /// Picks a version. Its loader builds are asked for next.
    pub fn pick_version(&mut self, version: String) {
        self.version = Some(version);
        self.reset_builds();
    }

    pub fn reset_builds(&mut self) {
        self.build = None;
        self.builds = Load::Loading;
    }

    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// Takes the loader's builds for a version, and picks the newest stable one. An answer for another version is dropped.
    pub fn set_builds(&mut self, minecraft: &str, result: Result<Vec<LoaderVersion>, String>) {
        if self.version.as_deref() != Some(minecraft) {
            return;
        }
        if let Ok(builds) = &result {
            self.build = newest_build(builds);
        }
        self.builds = result.into();
    }

    pub fn set_worlds(&mut self, count: usize) {
        self.worlds = count;
    }

    /// The game the wizard moves the instance onto, once the version and the loader's build are known.
    pub fn target(&self) -> Option<Game> {
        let instance = self.instance.as_ref()?;
        let loader_version = match instance.loader {
            Loader::Vanilla => None,
            _ => Some(self.build.clone()?),
        };
        Some(Game {
            minecraft_version: self.version.clone()?,
            loader: instance.loader,
            loader_version,
        })
    }

    /// Whether the Target step can continue: the target is known, and it is another Minecraft version.
    fn can_scan(&self) -> bool {
        let current = self.instance.as_ref().map(|instance| instance.mc_version.as_str());
        self.target().is_some_and(|target| Some(target.minecraft_version.as_str()) != current)
    }

    /// Whether the target is older than the version the instance runs. Both have to be in Mojang's list, which is newest first.
    fn is_older(&self) -> bool {
        let (Some(versions), Some(instance), Some(version)) = (self.versions.ready(), &self.instance, &self.version) else {
            return false;
        };
        let place = |id: &str| versions.iter().position(|entry| entry.id == id);
        place(version)
            .zip(place(&instance.mc_version))
            .is_some_and(|(target, current)| target > current)
    }

    /// Moves to the Mods step. Returns the game to scan for, unless the scan there is already for it.
    pub fn begin_scan(&mut self) -> Option<Game> {
        if !self.can_scan() {
            return None;
        }
        let target = self.target()?;
        self.step = Step::Mods;
        if self.scanned.as_ref() == Some(&target) && self.scan.ready().is_some() {
            return None;
        }
        self.generation += 1;
        self.scan = Load::Loading;
        self.scanned = Some(target.clone());
        self.choices.clear();
        Some(target)
    }

    /// Drops the scan, so the next one starts over. The mods changed since it was made.
    pub fn forget_scan(&mut self) {
        self.scanned = None;
        self.scan = Load::Loading;
    }

    /// Takes the scan's answer. An instance with no mods has nothing to choose, so the wizard goes on to the review.
    pub fn set_scan(&mut self, generation: u64, result: Result<Scan, String>) {
        if generation != self.generation {
            return;
        }
        if let Ok(scan) = &result {
            self.choices = scan.defaults();
            self.problems_only = !scan.all_ready();
            if scan.mods.is_empty() && self.step == Step::Mods {
                self.step = Step::Review;
            }
        }
        self.scan = result.into();
    }

    pub fn set_problems_only(&mut self, on: bool) {
        self.problems_only = on;
    }

    pub fn set_snapshots(&mut self, on: bool) {
        self.snapshots = on;
    }

    pub fn set_backup(&mut self, on: bool) {
        self.backup = on;
        self.acknowledged = false;
    }

    pub fn set_acknowledged(&mut self, on: bool) {
        self.acknowledged = on;
    }

    pub fn choose(&mut self, file: String, choice: Choice) {
        self.choices.insert(file, choice);
    }

    pub fn choose_all(&mut self, section: Section, choice: Choice) {
        let Some(scan) = self.scan.ready() else { return };
        let names: Vec<String> = scan
            .mods
            .iter()
            .filter(|found| Section::of(found) == section)
            .map(|found| found.file.file_name.clone())
            .collect();
        self.choices.extend(names.into_iter().map(|name| (name, choice)));
    }

    /// Goes to the Review step, once every mod has a choice.
    pub fn review(&mut self) {
        if self.changes().is_some() {
            self.step = Step::Review;
        }
    }

    /// Goes back a step. An instance with no mods skips the Mods step both ways.
    pub fn previous(&mut self) {
        self.step = match self.step {
            Step::Review if self.scan.ready().is_some_and(|scan| !scan.mods.is_empty()) => Step::Mods,
            Step::Run => Step::Run,
            _ => Step::Target,
        };
    }

    pub fn changes(&self) -> Option<Changes> {
        self.scan.ready()?.changes(&self.choices)
    }

    /// Whether the worlds are backed up: there are some, and the switch is on.
    pub fn backs_up(&self) -> bool {
        self.worlds > 0 && self.backup
    }

    /// Whether the migration can start: going without a backup has to be accepted first.
    pub fn can_start(&self) -> bool {
        (self.worlds == 0 || self.backup || self.acknowledged) && self.changes().is_some()
    }

    /// The migration was queued as job `job`.
    pub fn started(&mut self, job: u64) {
        self.job = Some(job);
        self.outcome = None;
        self.step = Step::Run;
    }

    /// The migration was stopped before it changed anything, so the review shows again.
    pub fn stopped(&mut self) {
        self.job = None;
        self.step = Step::Review;
    }

    /// The page. `job` is the migration's job while it is in the queue.
    pub fn view<'a>(&'a self, window: Size, job: Option<&'a Job>) -> Element<'a, Message> {
        let Some(instance) = &self.instance else {
            return Space::new().into();
        };
        let (index, body) = match self.step {
            Step::Target => (0, target::view(self, instance)),
            Step::Mods => (1, mods::view(self, instance, window)),
            Step::Review => (2, review::view(self, instance)),
            Step::Run => (3, run::view(self, instance, job)),
        };
        column![stepper(&steps(), index, Some(self.caption(instance))), body]
            .width(Fill)
            .height(Fill)
            .into()
    }

    /// The instance and the versions the wizard moves between.
    fn caption(&self, instance: &Instance) -> String {
        match &self.version {
            Some(version) if self.step != Step::Target => format!("{} · {} → {version}", instance.name, instance.mc_version),
            _ => format!("{} · {}", instance.name, instance.mc_version),
        }
    }
}

/// The build a loader's list offers first: its newest stable one, or its newest.
pub fn newest_build(builds: &[LoaderVersion]) -> Option<String> {
    builds
        .iter()
        .find(|build| build.stable)
        .or_else(|| builds.first())
        .map(|build| build.version.clone())
}

/// A step's body: a centred column under a title and a line, which scrolls when the window is short.
fn page<'a>(title: String, subtitle: String, content: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let head = column![typography::h2(title), typography::small(subtitle).color(color::text_muted())].spacing(6);
    let body = container(column![head, column(content).spacing(16).width(Fill)].spacing(22).width(Fill))
        .max_width(COLUMN_WIDTH)
        .width(Fill);
    crate::app::components::scrollbar::scroll(
        container(body)
            .width(Fill)
            .align_x(Alignment::Center)
            .padding(Padding::new(28.0).left(MARGIN).right(MARGIN)),
    )
    .width(Fill)
    .height(Fill)
    .into()
}

/// The bar at the foot of a step: a line on the left, and its buttons on the right.
fn footer<'a>(line: String, buttons: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    container(
        row![
            text(line).size(12.5).font(fonts::Inter::MEDIUM).color(color::text_muted()).width(Fill),
            row(buttons).spacing(12).align_y(Alignment::Center),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    )
    .padding(Padding::new(14.0).left(MARGIN).right(MARGIN))
    .width(Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(color::surface_bg2())),
        border: Border {
            color: color::surface_line(),
            width: 1.0,
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// A note the user should read before going on, in amber.
fn warning<'a>(line: String) -> Element<'a, Message> {
    let glyph = crate::app::theme::utility::icon(aurora_leaf::Icon::lucide().info(), 15.0, Some((color::amber(), color::amber())));
    container(
        row![glyph, typography::small(line).color(color::text_default()).width(Fill)]
            .spacing(12)
            .align_y(Alignment::Center),
    )
    .padding(14.0)
    .width(Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(color::amber_tint())),
        border: Border {
            color: color::amber(),
            width: 1.0,
            radius: 12.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// What switching off a mod breaks, as a note for each.
fn broken_notes<'a>(state: &State) -> Vec<Element<'a, Message>> {
    let Some(scan) = state.scan.ready() else {
        return Vec::new();
    };
    scan.broken(&state.choices)
        .into_iter()
        .map(|(gone, needs)| {
            warning(lang::t_with(
                "migrate.broken",
                &[("mod", gone.as_str()), ("needs", needs.join(", ").as_str())],
            ))
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../../tests/app/pages/migrate/mod.rs"]
mod tests;
