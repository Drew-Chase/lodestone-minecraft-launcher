//! The Advanced tab: settings for troubleshooting the launcher itself. So far, the present mode the window draws with, listed
//! with what each mode does.

use aurora_leaf::Icon;
use iced::widget::{Column, Space, button, column, container, row, text};
use iced::{Background, Border, Element, Fill, Padding, alignment};

use super::edit::Edit;
use super::{Message, card};
use crate::app::components::badge::Badge;
use crate::app::lang;
use crate::app::preferences::SettingsValues;
use crate::app::present_mode::{self, PRESENT_MODES, PresentMode, Startup};
use crate::app::theme::{color, fonts, utility};

/// The Advanced tab: the present mode card.
pub fn view<'a>(settings: &SettingsValues) -> Element<'a, Message> {
    column![card(
        lang::t("settings.advanced.present_title"),
        lang::t("settings.advanced.present_subtitle"),
        present_body(settings.advanced.present_mode, present_mode::startup()),
    )]
    .spacing(24)
    .width(Fill)
    .into()
}

/// The notices about this start, every mode as a choice with its description, then the note on when a change applies.
fn present_body<'a>(chosen: PresentMode, startup: Option<&Startup>) -> Element<'a, Message> {
    let options = Column::with_children(PRESENT_MODES.map(|mode| option(mode, mode == chosen, startup))).spacing(8);
    let footnote = text(lang::t("settings.advanced.present_footnote"))
        .size(12)
        .font(fonts::Inter::REGULAR)
        .color(color::text_muted());
    Column::with_children(notices(chosen, startup))
        .push(options)
        .push(footnote)
        .spacing(16)
        .into()
}

/// What this start did with the setting: an `ICED_PRESENT_MODE` that wins over it, a choice that waits for a restart, and a
/// mode the last start could not open its window with.
fn notices<'a>(chosen: PresentMode, startup: Option<&Startup>) -> Vec<Element<'a, Message>> {
    let Some(startup) = startup else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    if let Some(value) = &startup.overridden {
        lines.push(notice(lang::t_with("settings.advanced.present_overridden", &[("value", value)])));
    } else if chosen != startup.setting {
        lines.push(notice(lang::t_with("settings.advanced.present_restart", &[("mode", mode_name(chosen))])));
    }
    if let Some(failed) = startup.fell_back {
        lines.push(notice(lang::t_with(
            "settings.advanced.present_fell_back",
            &[("mode", mode_name(failed)), ("fallback", mode_name(startup.setting))],
        )));
    }
    lines
}

/// One notice: an info mark and its text.
fn notice<'a>(line: String) -> Element<'a, Message> {
    let ink = color::text_default();
    row![
        utility::icon(Icon::lucide().info(), 14.0, Some((ink, ink))),
        text(line).size(12).font(fonts::Inter::MEDIUM).color(ink),
    ]
    .spacing(8)
    .align_y(alignment::Vertical::Center)
    .into()
}

/// One mode: a radio mark, its name with its tags, and what it does. A press picks it.
fn option<'a>(mode: PresentMode, selected: bool, startup: Option<&Startup>) -> Element<'a, Message> {
    let in_use = startup.is_some_and(|startup| startup.overridden.is_none() && startup.setting == mode);
    let mut title = row![text(mode_name(mode)).size(14).font(fonts::Inter::SEMI_BOLD).color(color::text_headline())]
        .spacing(8)
        .align_y(alignment::Vertical::Center);
    if mode == PresentMode::Automatic {
        title = title.push(Badge::new(lang::t("settings.advanced.present_recommended"), color::primary(), color::primary_tint()).compact());
    }
    if in_use {
        title = title.push(Badge::new(lang::t("settings.advanced.present_in_use"), color::cyan(), color::cyan_tint()).compact());
    }
    let mut details = column![
        title,
        text(mode_description(mode))
            .size(12)
            .font(fonts::Inter::REGULAR)
            .color(color::text_muted()),
    ]
    .spacing(4)
    .width(Fill);
    if let Some(startup) = startup.filter(|_| mode == PresentMode::Automatic) {
        details = details.push(
            text(lang::t_with("settings.advanced.present_picks", &[("mode", mode_name(startup.automatic))]))
                .size(12)
                .font(fonts::Inter::MEDIUM)
                .color(color::text_default()),
        );
    }
    button(row![container(radio(selected)).padding(Padding::new(0.0).top(1.0)), details].spacing(14))
        .width(Fill)
        .padding(Padding::new(0.0).left(16.0).right(16.0).top(12.0).bottom(12.0))
        .on_press(Message::Edit(Edit::PresentMode(mode)))
        .style(move |_, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered | button::Status::Pressed => color::surface_bg3(),
                _ => color::surface_bg2(),
            })),
            border: Border {
                radius: 12.0.into(),
                width: 1.0,
                color: if selected { color::primary() } else { color::surface_line() },
            },
            ..button::Style::default()
        })
        .into()
}

/// A radio mark: a ring, with a dot in the accent while it is the choice.
fn radio<'a>(selected: bool) -> Element<'a, Message> {
    let dot = container(Space::new().width(8).height(8)).style(move |_| container::Style {
        background: selected.then(|| Background::Color(color::primary())),
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    container(dot)
        .width(18)
        .height(18)
        .align_x(alignment::Horizontal::Center)
        .align_y(alignment::Vertical::Center)
        .style(move |_| container::Style {
            border: Border {
                radius: 9.0.into(),
                width: 1.5,
                color: if selected { color::primary() } else { color::surface_line_strong() },
            },
            ..container::Style::default()
        })
        .into()
}

/// A mode's name.
fn mode_name(mode: PresentMode) -> &'static str {
    match mode {
        PresentMode::Automatic => lang::t("settings.advanced.present.automatic"),
        PresentMode::Vsync => lang::t("settings.advanced.present.vsync"),
        PresentMode::NoVsync => lang::t("settings.advanced.present.no_vsync"),
        PresentMode::Fifo => lang::t("settings.advanced.present.fifo"),
        PresentMode::FifoRelaxed => lang::t("settings.advanced.present.fifo_relaxed"),
        PresentMode::Mailbox => lang::t("settings.advanced.present.mailbox"),
        PresentMode::Immediate => lang::t("settings.advanced.present.immediate"),
    }
}

/// What a mode does.
fn mode_description(mode: PresentMode) -> &'static str {
    match mode {
        PresentMode::Automatic => lang::t("settings.advanced.present_desc.automatic"),
        PresentMode::Vsync => lang::t("settings.advanced.present_desc.vsync"),
        PresentMode::NoVsync => lang::t("settings.advanced.present_desc.no_vsync"),
        PresentMode::Fifo => lang::t("settings.advanced.present_desc.fifo"),
        PresentMode::FifoRelaxed => lang::t("settings.advanced.present_desc.fifo_relaxed"),
        PresentMode::Mailbox => lang::t("settings.advanced.present_desc.mailbox"),
        PresentMode::Immediate => lang::t("settings.advanced.present_desc.immediate"),
    }
}
