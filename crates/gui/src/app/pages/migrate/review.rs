//! The Review step: everything the migration changes, and whether the worlds are backed up first.

use iced::widget::{column, row, text};
use iced::{Alignment, Element, Fill, Padding};

use super::{Message, State, broken_notes, footer, page, warning};
use crate::app::components::checkbox::{self, State as Tick};
use crate::app::components::panel::{divided_panel, panel_with_padding};
use crate::app::components::setting_row::described_setting;
use crate::app::components::{TextButton, Toggle, typography};
use crate::app::install::migrate::plan::{Changes, Scan};
use crate::app::lang;
use crate::app::pages::library::instance::Instance;
use crate::app::theme::{color, fonts};

pub fn view<'a>(state: &'a State, instance: &'a Instance) -> Element<'a, Message> {
    let version = state.version.as_deref().unwrap_or_default();
    let mut content = Vec::new();
    if let (Some(scan), Some(changes)) = (state.scan.ready(), state.changes()) {
        content.extend(broken_notes(state));
        content.extend(lists(scan, &changes));
        if !scan.mods.is_empty() && changes == Changes::default() {
            content.push(typography::body(lang::t("migrate.review.no_changes")).color(color::text_muted()).into());
        }
    }
    if state.worlds > 0 {
        content.push(backup(state));
    }
    if state.is_older() {
        content.push(warning(lang::t("migrate.target.older").to_string()));
    }
    content.push(typography::small(lang::t("migrate.review.untouched")).color(color::text_muted()).into());

    let back = TextButton::ghost(lang::t("migrate.back")).on_press(Message::Previous);
    let start = TextButton::primary(lang::t_with("migrate.review.start", &[("version", version)]))
        .on_press(Message::Next)
        .disabled(!state.can_start());
    column![
        page(
            lang::t("migrate.review.title").to_string(),
            lang::t_with(
                "migrate.review.subtitle",
                &[("name", instance.name.as_str()), ("from", instance.mc_version.as_str()), ("to", version)],
            ),
            content,
        ),
        footer(String::new(), vec![back.into(), start.into()]),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

/// The mods updated, added and switched off, each in its own panel. An empty list is left out.
fn lists<'a>(scan: &'a Scan, changes: &Changes) -> Vec<Element<'a, Message>> {
    let found = |file: &str| scan.mods.iter().find(|found| found.file.file_name == file);
    let mut updated = Vec::new();
    let mut added = Vec::new();
    for install in &changes.install {
        let new = install.release.version_label().to_string();
        match install.replaces.as_deref().and_then(found) {
            Some(found) => {
                let old = found.file.version.as_deref().unwrap_or("?");
                updated.push((found.file.name.clone(), format!("{old} → {new}")));
            }
            None => added.push((install.release.name.clone(), new)),
        }
    }
    let disabled = changes
        .disable
        .iter()
        .map(|file| {
            let name = found(file).map_or_else(|| file.clone(), |found| found.file.name.clone());
            (name, String::new())
        })
        .collect();
    [
        ("migrate.review.disabled", disabled),
        ("migrate.review.added", added),
        ("migrate.review.updated", updated),
    ]
    .into_iter()
    .filter(|(_, rows): &(_, Vec<(String, String)>)| !rows.is_empty())
    .map(|(title, rows)| {
        let count = rows.len();
        let rows = rows.into_iter().map(|(name, detail)| change(name, detail)).collect();
        column![
            typography::h3(lang::t_count(title, count)),
            divided_panel(rows, Padding::new(0.0).left(16.0).right(16.0)),
        ]
        .spacing(10)
        .width(Fill)
        .into()
    })
    .collect()
}

fn change<'a>(name: String, detail: String) -> Element<'a, Message> {
    row![
        text(name).size(13).font(fonts::Inter::MEDIUM).color(color::text_default()).width(Fill),
        text(detail).size(11.5).font(fonts::JetBrainsMono::REGULAR).color(color::text_muted()),
    ]
    .spacing(16)
    .align_y(Alignment::Center)
    .padding(Padding::new(0.0).top(9.0).bottom(9.0))
    .into()
}

/// The backup switch. Turning it off asks the user to accept what that means.
fn backup(state: &State) -> Element<'_, Message> {
    let switch = described_setting(
        lang::t_count("migrate.review.backup", state.worlds),
        lang::t("migrate.review.backup_hint"),
        Toggle::new(state.backup).on_toggle(Message::BackUp(!state.backup)),
    );
    if state.backup {
        return panel_with_padding(switch, Padding::new(0.0).left(16.0).right(16.0));
    }
    let tick = if state.acknowledged { Tick::Checked } else { Tick::Unchecked };
    let accept = row![
        checkbox::checkbox(tick, Message::Acknowledge(!state.acknowledged)),
        typography::small(lang::t("migrate.review.no_backup"))
            .color(color::text_default())
            .width(Fill),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    panel_with_padding(column![switch, accept].spacing(4), Padding::new(0.0).left(16.0).right(16.0).bottom(16.0))
}
