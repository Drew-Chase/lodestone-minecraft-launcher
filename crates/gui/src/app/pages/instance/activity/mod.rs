//! Mod activity as a table: what the mods of an instance touched in its monitored runs, with a search, a kind filter, a risk
//! filter and a run picker. Each line is one distinct access, with its risk score and the reasons for it. The same table
//! shows one mod's log in the Mods tab's access log dialog, and every mod's in the Logs tab, where it adds a Mod column.
//! The root reads the rows from the database and scores them; the table filters, merges and sorts them as the controls
//! change.

use std::collections::HashMap;

use iced_color_extension::rgb;

use crate::app::activity::risk::{Assessment, Level};
use crate::app::database::activity::ActivityRow;
use crate::app::lang;
use crate::app::pages::resource::Load;
use crate::app::theme::color;

use aurora_leaf::Icon;
use iced::Color;

pub mod view;

/// The most rows the table draws. A narrower filter shows the rest.
pub const ROWS_SHOWN: usize = 300;

/// What a mod touched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    File,
    Network,
    Process,
    Native,
    Code,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::File, Kind::Network, Kind::Process, Kind::Native, Kind::Code];

    /// The kind the agent wrote, or `None` for one this launcher does not know.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "file" => Some(Kind::File),
            "network" => Some(Kind::Network),
            "process" => Some(Kind::Process),
            "native" => Some(Kind::Native),
            "code" => Some(Kind::Code),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::File => lang::t("activity.kind.file"),
            Kind::Network => lang::t("activity.kind.network"),
            Kind::Process => lang::t("activity.kind.process"),
            Kind::Native => lang::t("activity.kind.native"),
            Kind::Code => lang::t("activity.kind.code"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Kind::File => Icon::lucide().file(),
            Kind::Network => Icon::lucide().globe(),
            Kind::Process => Icon::lucide().terminal(),
            Kind::Native => Icon::lucide().cpu(),
            Kind::Code => Icon::lucide().code(),
        }
    }
}

/// The label an operation shows as.
fn operation_label(operation: &str) -> &'static str {
    match operation {
        "read" => lang::t("activity.op.read"),
        "write" => lang::t("activity.op.write"),
        "delete" => lang::t("activity.op.delete"),
        "list" => lang::t("activity.op.list"),
        "move" => lang::t("activity.op.move"),
        "request" => lang::t("activity.op.request"),
        "connect" => lang::t("activity.op.connect"),
        "resolve" => lang::t("activity.op.resolve"),
        "start" => lang::t("activity.op.start"),
        "load" => lang::t("activity.op.load"),
        _ => lang::t("activity.op.other"),
    }
}

/// The least risk a row must have to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RiskFilter {
    #[default]
    All,
    MediumUp,
    HighUp,
}

impl RiskFilter {
    pub const ALL: [RiskFilter; 3] = [RiskFilter::All, RiskFilter::MediumUp, RiskFilter::HighUp];

    fn label(self) -> &'static str {
        match self {
            RiskFilter::All => lang::t("activity.filter.all_risks"),
            RiskFilter::MediumUp => lang::t("activity.filter.medium_up"),
            RiskFilter::HighUp => lang::t("activity.filter.high_up"),
        }
    }

    fn admits(self, level: Level) -> bool {
        match self {
            RiskFilter::All => true,
            RiskFilter::MediumUp => level >= Level::Medium,
            RiskFilter::HighUp => level >= Level::High,
        }
    }
}

/// The column the table is sorted by. Risk and the counts sort highest first, the rest in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Column {
    #[default]
    Risk,
    Mod,
    Kind,
    Target,
    Count,
    LastSeen,
}

/// One kept row with its score, as the root hands it over.
#[derive(Debug, Clone)]
pub struct Scored {
    pub row: ActivityRow,
    pub assessment: Assessment,
}

/// One line of the table: an access merged over the runs the filter keeps.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The mod the access is kept under.
    pub mod_key: String,
    pub kind: Option<Kind>,
    pub kind_key: String,
    pub operation: String,
    pub target: String,
    pub via: String,
    pub count: i64,
    pub first_at: i64,
    pub last_at: i64,
    pub assessment: Assessment,
}

/// What the root read for the dialog.
#[derive(Debug, Clone)]
pub struct LogData {
    pub rows: Vec<Scored>,
    /// The monitored runs kept for the instance, newest first.
    pub runs: Vec<i64>,
}

/// The dialog's state.
#[derive(Debug)]
pub struct AccessLog {
    /// The mod's name, for the title.
    pub name: String,
    /// The key the mod's log is kept under.
    pub key: String,
    /// Whether the instance monitors its mods now.
    pub monitoring: bool,
    /// Whether this build carries the agent at all.
    pub available: bool,
    /// Whether the table lists every mod of the instance, with a Mod column, rather than one mod's log.
    pub show_mod: bool,
    /// Each mod's display name, by the key its log is kept under. A key with no name here shows as it is.
    pub names: HashMap<String, String>,
    pub data: Load<LogData>,
    query: String,
    kind: Option<Kind>,
    risk: RiskFilter,
    /// The run shown, by its start; `None` shows every run merged.
    run: Option<i64>,
    sort: Column,
    descending: bool,
    /// The table's lines under the current filter, sorted.
    entries: Vec<Entry>,
}

/// The dialog's messages. All but [`LogMessage::Clear`] and [`LogMessage::Monitor`] are the tab's own.
#[derive(Debug, Clone)]
pub enum LogMessage {
    Query(String),
    Kind(Option<Kind>),
    Risk(RiskFilter),
    Run(Option<i64>),
    Sort(Column),
    /// Forgets the mod's log, in every run.
    Clear,
    /// Turns Monitor mod activity on for the instance.
    Monitor,
    /// Closes the dialog. The tab maps it to its own close.
    Close,
}

impl LogMessage {
    pub fn is_local(&self) -> bool {
        !matches!(self, LogMessage::Clear | LogMessage::Monitor)
    }
}

impl AccessLog {
    pub fn new(name: String, key: String, monitoring: bool, available: bool) -> Self {
        Self {
            name,
            key,
            monitoring,
            available,
            show_mod: false,
            names: HashMap::new(),
            data: Load::Loading,
            query: String::new(),
            kind: None,
            risk: RiskFilter::All,
            run: None,
            sort: Column::Risk,
            descending: true,
            entries: Vec::new(),
        }
    }

    /// The table of every mod of an instance, as the Logs tab shows it.
    pub fn for_instance(monitoring: bool, available: bool) -> Self {
        Self {
            show_mod: true,
            ..Self::new(String::new(), String::new(), monitoring, available)
        }
    }

    /// Takes what the root read, and lays the table out again.
    pub fn set_data(&mut self, data: Result<LogData, String>) {
        self.data = match data {
            Ok(data) => {
                if self.run.is_some_and(|run| !data.runs.contains(&run)) {
                    self.run = None;
                }
                Load::Loaded(data)
            }
            Err(error) => Load::Failed(error),
        };
        self.refilter();
    }

    pub fn update(&mut self, message: &LogMessage) {
        match message {
            LogMessage::Query(query) => self.query = query.clone(),
            LogMessage::Kind(kind) => self.kind = *kind,
            LogMessage::Risk(risk) => self.risk = *risk,
            LogMessage::Run(run) => self.run = *run,
            LogMessage::Sort(column) => {
                if self.sort == *column {
                    self.descending = !self.descending;
                } else {
                    self.sort = *column;
                    self.descending = matches!(column, Column::Risk | Column::Count | Column::LastSeen);
                }
            }
            LogMessage::Clear | LogMessage::Monitor | LogMessage::Close => return,
        }
        self.refilter();
    }

    /// The name `key` shows as: the mod's display name when the folder holds it, else the key.
    pub fn name_of<'a>(&'a self, key: &'a str) -> &'a str {
        self.names.get(key).map_or(key, String::as_str)
    }

    /// The table's lines: the kept rows of the chosen run, or of every run merged by access, that pass the search and the
    /// filters, in the chosen order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn refilter(&mut self) {
        let Load::Loaded(data) = &self.data else {
            self.entries.clear();
            return;
        };
        let query = self.query.to_lowercase();
        let mut merged: Vec<Entry> = Vec::new();
        let mut index: HashMap<(&str, &str, &str, &str, &str), usize> = HashMap::new();
        for scored in &data.rows {
            let row = &scored.row;
            if self.run.is_some_and(|run| run != row.run) {
                continue;
            }
            let kind = Kind::from_key(&row.kind);
            if self.kind.is_some() && kind != self.kind {
                continue;
            }
            if !self.risk.admits(scored.assessment.level()) {
                continue;
            }
            let matches = |text: &str| text.to_lowercase().contains(&query);
            if !query.is_empty() && !matches(&row.target) && !matches(&row.via) && !matches(&row.mod_key) && !matches(self.name_of(&row.mod_key)) {
                continue;
            }
            let key = (
                row.mod_key.as_str(),
                row.via.as_str(),
                row.kind.as_str(),
                row.operation.as_str(),
                row.target.as_str(),
            );
            match index.get(&key) {
                Some(&at) => {
                    let entry = &mut merged[at];
                    entry.count += row.count;
                    entry.first_at = entry.first_at.min(row.first_at);
                    entry.last_at = entry.last_at.max(row.last_at);
                }
                None => {
                    index.insert(key, merged.len());
                    merged.push(Entry {
                        mod_key: row.mod_key.clone(),
                        kind,
                        kind_key: row.kind.clone(),
                        operation: row.operation.clone(),
                        target: row.target.clone(),
                        via: row.via.clone(),
                        count: row.count,
                        first_at: row.first_at,
                        last_at: row.last_at,
                        assessment: scored.assessment.clone(),
                    });
                }
            }
        }
        sort_entries(&mut merged, self.sort, self.descending);
        self.entries = merged;
    }

    /// The highest risk among every kept row, whatever the filter shows.
    fn highest(&self) -> Option<&Assessment> {
        let Load::Loaded(data) = &self.data else {
            return None;
        };
        data.rows
            .iter()
            .map(|scored| &scored.assessment)
            .max_by_key(|assessment| assessment.score)
    }

    /// How many kept rows there are of each kind, whatever the filter shows.
    fn counts(&self) -> HashMap<Kind, usize> {
        let mut counts = HashMap::new();
        if let Load::Loaded(data) = &self.data {
            for scored in &data.rows {
                if let Some(kind) = Kind::from_key(&scored.row.kind) {
                    *counts.entry(kind).or_insert(0) += 1;
                }
            }
        }
        counts
    }
}

/// What one mod did across the kept runs, for the count chip beside it on the Mods tab: how many distinct accesses, and the
/// highest risk among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModActivity {
    pub accesses: usize,
    pub highest: Level,
}

/// [`ModActivity`] for every mod in `rows`, by mod key. An access counts once however many runs made it.
pub fn per_mod(rows: &[Scored]) -> HashMap<String, ModActivity> {
    let mut seen: HashMap<&str, std::collections::HashSet<(&str, &str, &str, &str)>> = HashMap::new();
    let mut highest: HashMap<&str, Level> = HashMap::new();
    for scored in rows {
        let row = &scored.row;
        seen.entry(row.mod_key.as_str())
            .or_default()
            .insert((row.via.as_str(), row.kind.as_str(), row.operation.as_str(), row.target.as_str()));
        let level = scored.assessment.level();
        let top = highest.entry(row.mod_key.as_str()).or_insert(level);
        *top = (*top).max(level);
    }
    seen.into_iter()
        .map(|(key, accesses)| {
            let summary = ModActivity {
                accesses: accesses.len(),
                highest: highest.get(key).copied().unwrap_or(Level::None),
            };
            (key.to_owned(), summary)
        })
        .collect()
}

/// Sorts `entries` by `column`. Ties fall back to the risk, then the target, so the order never jumps between redraws.
pub fn sort_entries(entries: &mut [Entry], column: Column, descending: bool) {
    entries.sort_by(|a, b| {
        let primary = match column {
            Column::Risk => a.assessment.score.cmp(&b.assessment.score),
            Column::Mod => a.mod_key.to_lowercase().cmp(&b.mod_key.to_lowercase()),
            Column::Kind => a.kind_key.cmp(&b.kind_key).then_with(|| a.operation.cmp(&b.operation)),
            Column::Target => a.target.to_lowercase().cmp(&b.target.to_lowercase()),
            Column::Count => a.count.cmp(&b.count),
            Column::LastSeen => a.last_at.cmp(&b.last_at),
        };
        let primary = if descending { primary.reverse() } else { primary };
        primary
            .then_with(|| b.assessment.score.cmp(&a.assessment.score))
            .then_with(|| a.target.cmp(&b.target))
    });
}

/// The ink and the fill a risk level shows in.
pub fn level_colors(level: Level) -> (Color, Color) {
    let danger = color::buttons::danger_background_hover();
    match level {
        Level::None => (color::text_muted(), rgb!(255, 255, 255, 6%)),
        Level::Low => (color::primary(), color::primary_tint()),
        Level::Medium => (color::amber(), color::amber_tint()),
        Level::High => (color::pink(), color::pink_tint()),
        Level::Critical => (danger, Color { a: 0.16, ..danger }),
    }
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/activity/mod.rs"]
mod tests;
