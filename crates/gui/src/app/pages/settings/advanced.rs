//! The Advanced tab: settings for troubleshooting the launcher itself. So far, the present mode the window draws with: a
//! dropdown of every mode, each with a one-line summary in the menu, and what the chosen one does beneath it.

use aurora_leaf::Icon;
use iced::widget::{Column, column, container, row, text};
use iced::{Background, Border, Element, Fill, Padding, alignment};

use super::edit::Edit;
use super::{Message, card};
use crate::app::components::Select;
use crate::app::components::panel::divided;
use crate::app::components::setting_row::described_setting;
use crate::app::lang;
use crate::app::preferences::SettingsValues;
use crate::app::present_mode::{self, PRESENT_MODES, PresentMode, Startup};
use crate::app::theme::{color, fonts, utility};

/// The width of the present mode dropdown, and of its menu, which is wider so each mode's line fits under its name.
const SELECT_WIDTH: f32 = 240.0;
const MENU_WIDTH: f32 = 340.0;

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

/// The dropdown row, what the chosen mode does, the notices about this start, then the note on when a change applies.
fn present_body<'a>(chosen: PresentMode, startup: Option<&Startup>) -> Element<'a, Message> {
    let footnote = text(lang::t("settings.advanced.present_footnote"))
        .size(12)
        .font(fonts::Inter::REGULAR)
        .color(color::text_muted());
    Column::new()
        .push(divided(vec![mode_row(chosen)]))
        .push(description(chosen, startup))
        .extend(notices(chosen, startup))
        .push(footnote)
        .spacing(16)
        .into()
}

/// The row with the dropdown. The menu is the shared one, which opens on the side of the trigger it fits and stays inside the
/// window. Each mode in it carries a one-line summary under its name. Automatic carries its Recommended tag in the trigger.
fn mode_row<'a>(chosen: PresentMode) -> Element<'a, Message> {
    let mut select = Select::new(PRESENT_MODES.map(mode_name), PRESENT_MODES.iter().position(|mode| *mode == chosen))
        .descriptions(PRESENT_MODES.map(mode_summary))
        .on_select(|index| Message::Edit(Edit::PresentMode(PRESENT_MODES[index])))
        .width(SELECT_WIDTH)
        .menu_width(MENU_WIDTH);
    if chosen == PresentMode::Automatic {
        select = select.badge(lang::t("settings.advanced.present_recommended"));
    }
    described_setting(
        lang::t("settings.advanced.present_mode"),
        lang::t("settings.advanced.present_mode_hint"),
        select,
    )
}

/// What the chosen mode does, in a panel under the dropdown. For Automatic, also the mode it picks on this system.
fn description<'a>(chosen: PresentMode, startup: Option<&Startup>) -> Element<'a, Message> {
    let mut lines = column![
        text(mode_name(chosen))
            .size(13)
            .font(fonts::Inter::SEMI_BOLD)
            .color(color::text_headline()),
        text(mode_description(chosen))
            .size(12)
            .font(fonts::Inter::REGULAR)
            .color(color::text_muted()),
    ]
    .spacing(4)
    .width(Fill);
    if let Some(startup) = startup.filter(|_| chosen == PresentMode::Automatic) {
        lines = lines.push(
            text(lang::t_with("settings.advanced.present_picks", &[("mode", mode_name(startup.automatic))]))
                .size(12)
                .font(fonts::Inter::MEDIUM)
                .color(color::text_default()),
        );
    }
    container(lines)
        .width(Fill)
        .padding(Padding::new(0.0).left(16.0).right(16.0).top(12.0).bottom(12.0))
        .style(|_| container::Style {
            background: Some(Background::Color(color::surface_bg2())),
            border: Border {
                radius: 12.0.into(),
                width: 1.0,
                color: color::surface_line(),
            },
            ..container::Style::default()
        })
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

/// A mode's one-line summary, for its row in the menu.
fn mode_summary(mode: PresentMode) -> &'static str {
    match mode {
        PresentMode::Automatic => lang::t("settings.advanced.present_short.automatic"),
        PresentMode::Vsync => lang::t("settings.advanced.present_short.vsync"),
        PresentMode::NoVsync => lang::t("settings.advanced.present_short.no_vsync"),
        PresentMode::Fifo => lang::t("settings.advanced.present_short.fifo"),
        PresentMode::FifoRelaxed => lang::t("settings.advanced.present_short.fifo_relaxed"),
        PresentMode::Mailbox => lang::t("settings.advanced.present_short.mailbox"),
        PresentMode::Immediate => lang::t("settings.advanced.present_short.immediate"),
    }
}
