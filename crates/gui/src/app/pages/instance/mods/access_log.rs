//! The access log of one mod: what it touched in the instance's monitored runs, as a table with a search, a kind filter, a
//! risk filter and a run picker. Each row is one distinct access, with its risk score and the reasons for it. The root reads
//! the rows from the database and scores them; the dialog filters, merges and sorts them as the controls change.

use std::collections::HashMap;

use aurora_leaf::Icon;
use chrono::{Local, TimeZone};
use iced::widget::{Space, Text, column, container, row, text_input};
use iced::{Background, Border, Color, Element, Fill, Length, Padding, alignment};
use iced_color_extension::rgb;

use crate::app::activity::risk::{Assessment, Level, Reason};
use crate::app::components::badge::Badge;
use crate::app::components::modal::Modal;
use crate::app::components::select::Select;
use crate::app::components::{TextButton, input};
use crate::app::database::activity::ActivityRow;
use crate::app::lang;
use crate::app::pages::resource::Load;
use crate::app::theme::{color, fonts, utility};

/// The width of the dialog's card: wide enough for a path beside its counts.
const WIDTH: f32 = 940.0;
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
        let mut index: HashMap<(&str, &str, &str, &str), usize> = HashMap::new();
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
            if !query.is_empty() && !row.target.to_lowercase().contains(&query) && !row.via.to_lowercase().contains(&query) {
                continue;
            }
            let key = (row.via.as_str(), row.kind.as_str(), row.operation.as_str(), row.target.as_str());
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

/// Sorts `entries` by `column`. Ties fall back to the risk, then the target, so the order never jumps between redraws.
pub fn sort_entries(entries: &mut [Entry], column: Column, descending: bool) {
    entries.sort_by(|a, b| {
        let primary = match column {
            Column::Risk => a.assessment.score.cmp(&b.assessment.score),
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

/// A risk's badge: its level, and its score when there is one.
fn risk_badge(assessment: &Assessment) -> Element<'static, LogMessage> {
    let level = assessment.level();
    let (ink, fill) = level_colors(level);
    Badge::new(format!("{} {}", lang::t(level.label_key()), assessment.score), ink, fill)
        .compact()
        .into()
}

/// When an access happened, in the player's time.
fn when(millis: i64) -> String {
    Local
        .timestamp_millis_opt(millis)
        .single()
        .map_or_else(String::new, |time| time.format("%Y-%m-%d %H:%M:%S").to_string())
}

/// The dialog's card.
pub fn view(dialog: &AccessLog) -> Element<'_, LogMessage> {
    let body: Element<'_, LogMessage> = match &dialog.data {
        Load::Loading => muted(lang::t("activity.loading")),
        Load::Failed(error) => muted(lang::t_with("activity.failed", &[("error", error.as_str())])),
        Load::Loaded(data) if data.rows.is_empty() => empty_state(dialog),
        Load::Loaded(data) => table_body(dialog, data),
    };
    let clear = TextButton::ghost(lang::t("activity.clear"));
    let clear = if matches!(&dialog.data, Load::Loaded(data) if !data.rows.is_empty()) {
        clear.on_press(LogMessage::Clear)
    } else {
        clear.disabled(true)
    };
    let footer = row![
        Text::new(lang::t("activity.note"))
            .size(11)
            .font(fonts::Inter::REGULAR)
            .color(color::text_placeholder())
            .width(Fill),
        clear,
    ]
    .spacing(16)
    .align_y(alignment::Vertical::Center);
    Modal::new(lang::t_with("activity.title", &[("name", dialog.name.as_str())]), body)
        .subtitle(lang::t("activity.subtitle"))
        .icon(Icon::lucide().activity(), color::primary(), color::primary_tint())
        .footer(footer)
        .on_close(LogMessage::Close)
        .close_on_scrim(true)
        .width(WIDTH)
        .into()
}

/// What the dialog says when the mod has no rows: monitoring is off, unavailable, or on with nothing recorded yet.
fn empty_state(dialog: &AccessLog) -> Element<'_, LogMessage> {
    if !dialog.available {
        return muted(lang::t("activity.unavailable"));
    }
    if !dialog.monitoring {
        return column![
            muted(lang::t("activity.off")),
            TextButton::primary(lang::t("activity.turn_on")).on_press(LogMessage::Monitor),
        ]
        .spacing(14)
        .into();
    }
    muted(lang::t("activity.nothing_yet"))
}

fn table_body<'a>(dialog: &'a AccessLog, data: &'a LogData) -> Element<'a, LogMessage> {
    let mut content = column![summary(dialog, data), toolbar(dialog, data), header(dialog)].spacing(14);
    let entries = dialog.entries();
    if entries.is_empty() {
        content = content.push(muted(lang::t("activity.no_match")));
    }
    let mut lines = column![].spacing(0);
    for entry in entries.iter().take(ROWS_SHOWN) {
        lines = lines.push(line(entry));
    }
    content = content.push(lines);
    if entries.len() > ROWS_SHOWN {
        let shown = ROWS_SHOWN.to_string();
        let total = entries.len().to_string();
        content = content.push(muted(lang::t_with(
            "activity.more",
            &[("shown", shown.as_str()), ("total", total.as_str())],
        )));
    }
    if !dialog.monitoring {
        content = content.push(muted(lang::t("activity.off_now")));
    }
    content.width(Fill).into()
}

/// The highest risk the mod reached, how many accesses of each kind, and how many runs the log covers.
fn summary<'a>(dialog: &'a AccessLog, data: &'a LogData) -> Element<'a, LogMessage> {
    let mut parts = row![].spacing(10).align_y(alignment::Vertical::Center);
    if let Some(highest) = dialog.highest() {
        parts = parts.push(
            Text::new(lang::t("activity.highest"))
                .size(12)
                .font(fonts::Inter::MEDIUM)
                .color(color::text_muted()),
        );
        parts = parts.push(risk_badge(highest));
    }
    let counts = dialog.counts();
    for kind in Kind::ALL {
        if let Some(count) = counts.get(&kind) {
            parts = parts.push(
                row![
                    utility::icon(kind.icon(), 13.0, Some((color::text_muted(), color::text_muted()))),
                    Text::new(format!("{} {count}", kind.label()))
                        .size(12)
                        .font(fonts::Inter::REGULAR)
                        .color(color::text_muted()),
                ]
                .spacing(5)
                .align_y(alignment::Vertical::Center),
            );
        }
    }
    parts = parts.push(Space::new().width(Fill));
    parts = parts.push(
        Text::new(lang::t_count("activity.runs", data.runs.len()))
            .size(12)
            .font(fonts::Inter::REGULAR)
            .color(color::text_placeholder()),
    );
    parts.into()
}

/// The search, the kind chips, the risk filter and the run picker.
fn toolbar<'a>(dialog: &'a AccessLog, data: &'a LogData) -> Element<'a, LogMessage> {
    let search = text_input(lang::t("activity.search"), &dialog.query)
        .on_input(LogMessage::Query)
        .style(input::style)
        .size(13)
        .padding(Padding::new(0.0).left(12).right(12).top(8).bottom(8))
        .width(220);
    let mut chips = row![chip(lang::t("activity.kind.all"), dialog.kind.is_none(), LogMessage::Kind(None))].spacing(6);
    for kind in Kind::ALL {
        chips = chips.push(chip(kind.label(), dialog.kind == Some(kind), LogMessage::Kind(Some(kind))));
    }
    let risk_index = RiskFilter::ALL.iter().position(|risk| *risk == dialog.risk);
    let risk = Select::new(RiskFilter::ALL.iter().map(|risk| risk.label()), risk_index)
        .on_select(|index| LogMessage::Risk(RiskFilter::ALL.get(index).copied().unwrap_or_default()))
        .width(150);
    let runs: Vec<Option<i64>> = std::iter::once(None).chain(data.runs.iter().copied().map(Some)).collect();
    let run_labels: Vec<String> = runs
        .iter()
        .map(|run| match run {
            None => lang::t("activity.all_runs").to_owned(),
            Some(started) => when(*started),
        })
        .collect();
    let run_index = runs.iter().position(|run| *run == dialog.run);
    let run = Select::new(run_labels, run_index)
        .on_select(move |index| LogMessage::Run(runs.get(index).copied().flatten()))
        .width(190);
    column![
        row![search, Space::new().width(Fill), risk, run]
            .spacing(10)
            .align_y(alignment::Vertical::Center),
        chips,
    ]
    .spacing(10)
    .into()
}

/// A kind chip, lit while it is the one shown.
fn chip(label: &'static str, active: bool, press: LogMessage) -> Element<'static, LogMessage> {
    let ink = if active { color::text_headline() } else { color::text_muted() };
    container(
        TextButton::content(Text::new(label).size(12).font(fonts::Inter::MEDIUM).color(ink))
            .padding(Padding::new(0.0).left(12.0).right(12.0).top(6.0).bottom(6.0))
            .on_press(press),
    )
    .style(move |_| container::Style {
        background: active.then_some(Background::Color(rgb!(255, 255, 255, 10%))),
        border: Border {
            radius: 999.0.into(),
            width: if active { 1.0 } else { 0.0 },
            color: color::surface_line_strong(),
        },
        ..container::Style::default()
    })
    .into()
}

const RISK_WIDTH: f32 = 110.0;
const KIND_WIDTH: f32 = 130.0;
const COUNT_WIDTH: f32 = 64.0;
const SEEN_WIDTH: f32 = 140.0;

/// The column headings. Each sorts the table by its column, and a second press turns the order round.
fn header(dialog: &AccessLog) -> Element<'_, LogMessage> {
    row![
        heading(lang::t("activity.column.risk"), Column::Risk, dialog, Length::Fixed(RISK_WIDTH)),
        heading(lang::t("activity.column.kind"), Column::Kind, dialog, Length::Fixed(KIND_WIDTH)),
        heading(lang::t("activity.column.target"), Column::Target, dialog, Length::Fill),
        heading(lang::t("activity.column.count"), Column::Count, dialog, Length::Fixed(COUNT_WIDTH)),
        heading(lang::t("activity.column.last_seen"), Column::LastSeen, dialog, Length::Fixed(SEEN_WIDTH)),
    ]
    .spacing(12)
    .padding(Padding::new(0.0).left(8).right(8))
    .into()
}

fn heading(label: &'static str, column: Column, dialog: &AccessLog, width: Length) -> Element<'static, LogMessage> {
    let active = dialog.sort == column;
    let ink = if active { color::text_headline() } else { color::text_placeholder() };
    let mut content = row![Text::new(label).size(11).font(fonts::JetBrainsMono::SEMI_BOLD).color(ink)]
        .spacing(4)
        .align_y(alignment::Vertical::Center);
    if active {
        let arrow = if dialog.descending {
            Icon::lucide().arrow_down()
        } else {
            Icon::lucide().arrow_up()
        };
        content = content.push(utility::icon(arrow, 11.0, Some((ink, ink))));
    }
    container(TextButton::content(content).padding(0).on_press(LogMessage::Sort(column)))
        .width(width)
        .into()
}

/// One access: its risk, kind and operation, what it touched with the reasons under it, how often, and when last.
fn line(entry: &Entry) -> Element<'_, LogMessage> {
    let kind: Element<'_, LogMessage> = match entry.kind {
        Some(kind) => row![
            utility::icon(kind.icon(), 13.0, Some((color::text_muted(), color::text_muted()))),
            Text::new(operation_label(&entry.operation))
                .size(12)
                .font(fonts::Inter::MEDIUM)
                .color(color::text_default()),
        ]
        .spacing(6)
        .align_y(alignment::Vertical::Center)
        .into(),
        None => Text::new(entry.kind_key.as_str()).size(12).color(color::text_muted()).into(),
    };
    let reasons = entry
        .assessment
        .reasons
        .iter()
        .filter(|reason| reason.weight() > 0 || entry.assessment.reasons.len() == 1)
        .map(|reason: &Reason| lang::t(reason.key()))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut detail = column![
        Text::new(entry.target.as_str())
            .size(12)
            .font(fonts::JetBrainsMono::REGULAR)
            .color(color::text_headline())
            .wrapping(iced::widget::text::Wrapping::Glyph),
    ]
    .spacing(3);
    let mut note = reasons;
    if !entry.via.is_empty() {
        let via = lang::t_with("activity.via", &[("name", entry.via.as_str())]);
        note = if note.is_empty() { via } else { format!("{note} · {via}") };
    }
    if !note.is_empty() {
        detail = detail.push(Text::new(note).size(11).font(fonts::Inter::REGULAR).color(color::text_muted()));
    }
    let content = row![
        container(risk_badge(&entry.assessment)).width(RISK_WIDTH),
        container(kind).width(KIND_WIDTH),
        detail.width(Fill),
        Text::new(entry.count.to_string())
            .size(12)
            .font(fonts::JetBrainsMono::REGULAR)
            .color(color::text_default())
            .width(COUNT_WIDTH),
        Text::new(when(entry.last_at))
            .size(11)
            .font(fonts::JetBrainsMono::REGULAR)
            .color(color::text_muted())
            .width(SEEN_WIDTH),
    ]
    .spacing(12)
    .align_y(alignment::Vertical::Center)
    .padding(Padding::new(8.0));
    container(content)
        .width(Fill)
        .style(|_| container::Style {
            border: Border {
                width: 0.0,
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}

fn muted(text: impl Into<String>) -> Element<'static, LogMessage> {
    Text::new(text.into())
        .size(12)
        .font(fonts::Inter::REGULAR)
        .color(color::text_muted())
        .into()
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/mods/access_log.rs"]
mod tests;
