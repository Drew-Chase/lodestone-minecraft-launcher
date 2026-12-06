//! The activity table's views: the summary line, the controls, the header bar and the lines, and what shows when there is
//! nothing to list.

use aurora_leaf::Icon;
use chrono::{Local, TimeZone};
use iced::widget::{Space, Text, column, container, mouse_area, row, text_input};
use iced::{Background, Border, Element, Fill, Length, Padding, alignment, mouse};
use iced_color_extension::rgb;

use super::*;
use crate::app::activity::risk::Reason;
use crate::app::components::badge::Badge;
use crate::app::components::select::Select;
use crate::app::components::{TextButton, input};
use crate::app::theme::{color, fonts, utility};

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

/// The table with its controls, or what shows while it loads, when it failed, or when there is nothing to list.
pub fn body(log: &AccessLog) -> Element<'_, LogMessage> {
    match &log.data {
        Load::Loading => muted(lang::t("activity.loading")),
        Load::Failed(error) => muted(lang::t_with("activity.failed", &[("error", error.as_str())])),
        Load::Loaded(data) if data.rows.is_empty() => empty_state(log),
        Load::Loaded(data) => table_body(log, data),
    }
}

/// The note on how far to trust the table, and the button that clears what it lists.
pub fn footer(log: &AccessLog) -> Element<'_, LogMessage> {
    let clear = TextButton::ghost(lang::t("activity.clear"));
    let clear = if matches!(&log.data, Load::Loaded(data) if !data.rows.is_empty()) {
        clear.on_press(LogMessage::Clear)
    } else {
        clear.disabled(true)
    };
    row![
        Text::new(lang::t("activity.note"))
            .size(11)
            .font(fonts::Inter::REGULAR)
            .color(color::text_placeholder())
            .width(Fill),
        clear,
    ]
    .spacing(16)
    .align_y(alignment::Vertical::Center)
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
    column![controls(dialog, data), rows(dialog)].spacing(14).width(Fill).into()
}

/// The summary, the filters and the header bar: what stays above the lines when the lines scroll on their own.
pub fn controls<'a>(dialog: &'a AccessLog, data: &'a LogData) -> Element<'a, LogMessage> {
    column![summary(dialog, data), toolbar(dialog, data), header(dialog)].spacing(14).into()
}

/// The lines the filters leave, and the notes under them.
pub fn rows(dialog: &AccessLog) -> Element<'_, LogMessage> {
    let mut content = column![].spacing(14);
    let entries = dialog.entries();
    if entries.is_empty() {
        content = content.push(muted(lang::t("activity.no_match")));
    }
    let mut lines = column![].spacing(0);
    for entry in entries.iter().take(ROWS_SHOWN) {
        lines = lines.push(line(entry, dialog));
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
    // The Logs tab spans the page, which fits every control on one line and leaves the lines more room. The dialog is narrower,
    // so its chips go on a line of their own.
    if dialog.show_mod {
        return row![search, chips, Space::new().width(Fill), risk, run]
            .spacing(10)
            .align_y(alignment::Vertical::Center)
            .into();
    }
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
const MOD_WIDTH: f32 = 140.0;
const KIND_WIDTH: f32 = 130.0;
const COUNT_WIDTH: f32 = 64.0;
const SEEN_WIDTH: f32 = 140.0;

/// The column headings. Each sorts the table by its column, and a second press turns the order round.
fn header(dialog: &AccessLog) -> Element<'_, LogMessage> {
    let mut headings = row![heading(lang::t("activity.column.risk"), Column::Risk, dialog, Length::Fixed(RISK_WIDTH))];
    if dialog.show_mod {
        headings = headings.push(heading(lang::t("activity.column.mod"), Column::Mod, dialog, Length::Fixed(MOD_WIDTH)));
    }
    let headings = headings
        .push(
            row![
                heading(lang::t("activity.column.kind"), Column::Kind, dialog, Length::Fixed(KIND_WIDTH)),
                heading(lang::t("activity.column.target"), Column::Target, dialog, Length::Fill),
                heading(lang::t("activity.column.count"), Column::Count, dialog, Length::Fixed(COUNT_WIDTH)),
                heading(lang::t("activity.column.last_seen"), Column::LastSeen, dialog, Length::Fixed(SEEN_WIDTH)),
            ]
            .spacing(12)
            .align_y(alignment::Vertical::Center),
        )
        .spacing(12)
        .align_y(alignment::Vertical::Center);
    // One solid bar across the table, with the headings as plain text on it, lined up with the rows below.
    container(headings)
        .width(Fill)
        .padding(Padding::new(0.0).left(8).right(8).top(9).bottom(9))
        .style(|_| container::Style {
            background: Some(Background::Color(color::surface_bg3())),
            border: Border {
                radius: 8.0.into(),
                width: 1.0,
                color: color::surface_line(),
            },
            ..container::Style::default()
        })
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
    // A plain pressable area, not a button: a button draws its own fill, which showed as a chip on the header bar.
    container(
        mouse_area(content)
            .interaction(mouse::Interaction::Pointer)
            .on_press(LogMessage::Sort(column)),
    )
    .width(width)
    .into()
}

/// One access: its risk, kind and operation, what it touched with the reasons under it, how often, and when last.
fn line<'a>(entry: &'a Entry, dialog: &'a AccessLog) -> Element<'a, LogMessage> {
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
        let via = lang::t_with("activity.via", &[("name", dialog.name_of(&entry.via))]);
        note = if note.is_empty() { via } else { format!("{note} · {via}") };
    }
    if !note.is_empty() {
        detail = detail.push(Text::new(note).size(11).font(fonts::Inter::REGULAR).color(color::text_muted()));
    }
    let mut content = row![container(risk_badge(&entry.assessment)).width(RISK_WIDTH)];
    if dialog.show_mod {
        // A name with no spaces (a jar stem) cannot wrap at a word, so it breaks anywhere rather than run into the next column.
        content = content.push(
            container(
                Text::new(dialog.name_of(&entry.mod_key))
                    .size(12)
                    .font(fonts::Inter::SEMI_BOLD)
                    .color(color::text_headline())
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            )
            .width(MOD_WIDTH)
            .clip(true),
        );
    }
    let content = content
        .push(
            row![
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
            .align_y(alignment::Vertical::Center),
        )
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
