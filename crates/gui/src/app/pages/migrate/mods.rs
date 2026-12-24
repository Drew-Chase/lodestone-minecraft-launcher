//! The Mods step: every mod sorted by how it stands against the target, with the choice each one takes.

use aurora_leaf::Icon;
use iced::widget::{Space, column, container, image, row, text};
use iced::{Alignment, Background, Border, Element, Fill, Length, Padding, Size};

use super::{Load, MARGIN, Message, Section, State, broken_notes, footer};
use crate::app::components::badge::Badge;
use crate::app::components::page::is_narrow;
use crate::app::components::panel::divided_panel;
use crate::app::components::scrollbar::scroll;
use crate::app::components::segmented::segmented;
use crate::app::components::{ProgressBar, TextButton, typography};
use crate::app::install::migrate::plan::{Choice, Found, Group, Reason, Scan};
use crate::app::lang;
use crate::app::pages::library::instance::Instance;
use crate::app::theme::{color, fonts, utility};

/// The side of a mod's icon.
const ICON: f32 = 34.0;

pub fn view<'a>(state: &'a State, instance: &'a Instance, window: Size) -> Element<'a, Message> {
    let back = || TextButton::ghost(lang::t("migrate.back")).on_press(Message::Previous).into();
    match &state.scan {
        Load::Loading => column![waiting(instance), footer(String::new(), vec![back()])].into(),
        Load::Failed(error) => {
            let retry = TextButton::primary(lang::t("migrate.retry")).on_press(Message::Retry).into();
            column![failed(error), footer(String::new(), vec![back(), retry])].into()
        }
        Load::Ready(scan) => {
            let left = scan.undecided(&state.choices);
            let label = if left == 0 {
                lang::t("migrate.mods.next").to_string()
            } else {
                lang::t_count("migrate.mods.decide", left)
            };
            let next = TextButton::primary(label).on_press(Message::Next).disabled(left > 0);
            column![
                list(state, scan, is_narrow(window.width)),
                footer(lang::t("migrate.mods.footer").to_string(), vec![back(), next.into()]),
            ]
            .into()
        }
    }
}

fn waiting(instance: &Instance) -> Element<'_, Message> {
    centred(
        column![
            typography::h2(lang::t("migrate.mods.scanning")),
            typography::small(lang::t_with("migrate.mods.scanning_hint", &[("name", instance.name.as_str())])).color(color::text_muted()),
            ProgressBar::new(0.0).indeterminate(true).width(Fill),
        ]
        .spacing(14)
        .into(),
    )
}

fn failed(error: &str) -> Element<'_, Message> {
    centred(
        column![
            typography::h2(lang::t("migrate.mods.scan_failed")),
            typography::small(error.to_string()).color(color::text_muted()),
        ]
        .spacing(14)
        .into(),
    )
}

fn centred(content: Element<'_, Message>) -> Element<'_, Message> {
    container(container(content).max_width(560).width(Fill))
        .center_x(Fill)
        .center_y(Fill)
        .padding(MARGIN)
        .into()
}

/// The counts and the filter, which stay in place, over the sections, which scroll.
fn list<'a>(state: &'a State, scan: &'a Scan, narrow: bool) -> Element<'a, Message> {
    let count = |section| scan.mods.iter().filter(|found| Section::of(found) == section).count();
    let mut badges = vec![badge(Section::Ready, count(Section::Ready) + count(Section::Declares))];
    for section in [Section::Blocked, Section::Undecided] {
        if count(section) > 0 {
            badges.push(badge(section, count(section)));
        }
    }
    let filter = segmented(
        &[(false, lang::t("migrate.mods.all")), (true, lang::t("migrate.mods.problems"))],
        state.problems_only,
        Message::ProblemsOnly,
    );
    let head = row![row(badges).spacing(8).width(Fill), filter].spacing(12).align_y(Alignment::Center);

    let mut body = broken_notes(state);
    for section in Section::ALL {
        if state.problems_only && !section.is_problem() {
            continue;
        }
        let mods: Vec<&Found> = scan.mods.iter().filter(|found| Section::of(found) == section).collect();
        if !mods.is_empty() {
            body.push(self::section(state, section, &mods, narrow));
        }
    }
    if body.is_empty() {
        body.push(typography::body(lang::t("migrate.mods.no_problems")).color(color::text_muted()).into());
    }
    let sections = container(column(body).spacing(22).width(Fill)).padding(Padding::new(0.0).left(MARGIN).right(MARGIN).bottom(24.0));
    column![
        container(head).padding(Padding::new(20.0).left(MARGIN).right(MARGIN).bottom(16.0)),
        scroll(sections).width(Fill).height(Fill),
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

fn badge<'a>(section: Section, count: usize) -> Element<'a, Message> {
    let (label, ink, fill) = match section {
        Section::Blocked => (lang::t_count("migrate.mods.count.blocked", count), color::pink(), color::pink_tint()),
        Section::Undecided => (lang::t_count("migrate.mods.count.undecided", count), color::amber(), color::amber_tint()),
        _ => (lang::t_count("migrate.mods.count.ready", count), color::primary(), color::primary_tint()),
    };
    Badge::new(label, ink, fill).into()
}

/// One section: its name and count, the buttons that set all of it, and its mods.
fn section<'a>(state: &'a State, section: Section, mods: &[&'a Found], narrow: bool) -> Element<'a, Message> {
    let (title, hint) = match section {
        Section::Undecided => (lang::t("migrate.mods.section.undecided"), lang::t("migrate.mods.section.undecided_hint")),
        Section::Blocked => (lang::t("migrate.mods.section.blocked"), lang::t("migrate.mods.section.blocked_hint")),
        Section::Declares => (lang::t("migrate.mods.section.declares"), lang::t("migrate.mods.section.declares_hint")),
        Section::Ready => (lang::t("migrate.mods.section.ready"), lang::t("migrate.mods.section.ready_hint")),
        Section::Off => (lang::t("migrate.mods.section.off"), lang::t("migrate.mods.section.off_hint")),
    };
    let names = column![
        typography::h3(format!("{title} ({})", mods.len())),
        typography::small(hint).color(color::text_muted()),
    ]
    .spacing(4)
    .width(Fill);
    let mut head = row![names].spacing(10).align_y(Alignment::Center);
    if section.is_problem() && mods.len() > 1 {
        for (label, choice) in [
            (lang::t("migrate.mods.keep_all"), Choice::Take),
            (lang::t("migrate.mods.disable_all"), Choice::Disable),
        ] {
            head = head.push(TextButton::ghost(label).on_press(Message::ChooseAll { section, choice }));
        }
    }
    let rows = mods.iter().map(|found| mod_row(state, section, found, narrow)).collect();
    column![head, divided_panel(rows, Padding::new(0.0).left(16.0).right(16.0))]
        .spacing(12)
        .width(Fill)
        .into()
}

fn mod_row<'a>(state: &'a State, section: Section, found: &'a Found, narrow: bool) -> Element<'a, Message> {
    let label = column![
        text(&found.file.name)
            .size(13.5)
            .font(fonts::Inter::SEMI_BOLD)
            .color(color::text_headline()),
        text(line(found)).size(12).font(fonts::Inter::REGULAR).color(color::text_muted()),
    ]
    .spacing(3)
    .width(Fill);
    let control: Element<'a, Message> = match section {
        Section::Ready | Section::Off => match (&found.update, found.file.enabled) {
            (_, false) => Badge::new(lang::t("migrate.mods.off"), color::text_muted(), color::surface_bg3()).into(),
            (Some(_), true) => Badge::new(lang::t("migrate.mods.update"), color::primary(), color::primary_tint()).into(),
            (None, true) => Badge::new(lang::t("migrate.mods.current"), color::text_muted(), color::surface_bg3()).into(),
        },
        Section::Undecided | Section::Blocked | Section::Declares => {
            let take = match (&found.update, section) {
                (Some(_), Section::Declares) => lang::t("migrate.mods.update"),
                (Some(_), _) => lang::t("migrate.mods.update_anyway"),
                (None, _) => lang::t("migrate.mods.keep"),
            };
            let file = found.file.file_name.clone();
            segmented(
                &[(Some(Choice::Take), take), (Some(Choice::Disable), lang::t("migrate.mods.disable"))],
                state.choices.get(&found.file.file_name).copied(),
                move |choice| Message::Choose {
                    file: file.clone(),
                    choice: choice.unwrap_or(Choice::Disable),
                },
            )
        }
    };
    let head = row![icon(found), label].spacing(12).align_y(Alignment::Center).width(Fill);
    let body: Element<'a, Message> = if narrow {
        column![head, row![Space::new().width(ICON + 12.0), control]].spacing(8).into()
    } else {
        row![head, control].spacing(16).align_y(Alignment::Center).into()
    };
    container(body).padding(Padding::new(0.0).top(11.0).bottom(11.0)).width(Fill).into()
}

/// The line under a mod's name: the versions it moves between, or why it cannot move.
fn line(found: &Found) -> String {
    let version = found.file.version.as_deref().unwrap_or("?");
    if let Group::Undecided(reason) = &found.group {
        return match reason {
            Reason::Unlinked => lang::t("migrate.reason.unlinked").to_string(),
            Reason::Excluded => lang::t("migrate.reason.excluded").to_string(),
            Reason::LookupFailed => lang::t("migrate.reason.lookup_failed").to_string(),
            Reason::NoKey => lang::t("migrate.reason.no_key").to_string(),
            Reason::MissingDependency(name) => lang::t_with("migrate.reason.dependency", &[("name", name.as_str())]),
        };
    }
    match (&found.update, &found.group) {
        (Some(release), _) => format!("{version} → {} · {}", release.version_label(), release.source.name()),
        (None, Group::Blocked) => lang::t_with("migrate.reason.blocked", &[("version", version)]),
        (None, _) => version.to_string(),
    }
}

fn icon(found: &Found) -> Element<'_, Message> {
    let picture: Element<'_, Message> = match &found.file.icon {
        Some(handle) => image(handle.clone())
            .width(ICON)
            .height(ICON)
            .border_radius(iced::border::Radius::from(8.0))
            .into(),
        None => utility::icon(Icon::lucide().package(), 16.0, Some((color::text_muted(), color::text_muted()))),
    };
    container(picture)
        .width(Length::Fixed(ICON))
        .height(Length::Fixed(ICON))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(|_| container::Style {
            background: Some(Background::Color(color::surface_bg3())),
            border: Border {
                radius: 8.0.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}
