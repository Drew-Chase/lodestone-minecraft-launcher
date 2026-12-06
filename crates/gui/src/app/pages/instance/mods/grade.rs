//! A mod's Modgrade badge: what Modgrade's checks found for the mod's file or project, beside its Update button and switch.
//! Pressing the badge opens a panel with the details and a link to the project's Modgrade page, which Modgrade's terms ask
//! for wherever its data shows.

use aurora_leaf::Icon;
use chrono::DateTime;
use iced::widget::{Space, Text, column, container, row};
use iced::{Background, Border, Color, Element, Padding, Shadow, Vector, alignment};
use iced_color_extension::rgb;
use lodestone_modgrade::{Project, Security};

use super::Message;
use crate::app::components::TextButton;
use crate::app::components::button::Variant;
use crate::app::components::popover::Popover;
use crate::app::lang;
use crate::app::theme::{color, fonts, utility};

/// The width of the details panel.
const PANEL_WIDTH: f32 = 320.0;

/// What Modgrade said of one mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grade {
    pub security: Security,
    /// The project the answer is about, with its page, reasons and coverage.
    pub project: Option<Project>,
    /// Whether the answer is for this exact file, by its hash, rather than for its project.
    pub for_file: bool,
    /// Whether Modgrade confirms malware in this download.
    pub confirmed: bool,
    /// What Modgrade knows of this exact file, which decides where the panel's link goes.
    pub file: FileCheck,
}

/// What Modgrade knows of the exact file the mod is, apart from its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileCheck {
    /// Modgrade checked this file; its page is at the address.
    Checked(String),
    /// Modgrade knows this file but has not checked it yet.
    NotChecked,
    /// Modgrade has no record of this file, or the launcher has no hash of it to ask with.
    NotScanned,
}

/// The label, icon, ink and fill a result shows with.
fn look(security: &Security) -> (&'static str, &'static str, Color, Color) {
    let danger = color::buttons::danger_background_hover();
    match security {
        Security::Passed => (
            lang::t("modgrade.passed"),
            Icon::lucide().shield_check(),
            color::primary(),
            color::primary_tint(),
        ),
        Security::Warning => (
            lang::t("modgrade.warning"),
            Icon::lucide().shield_exclamation_point(),
            color::amber(),
            color::amber_tint(),
        ),
        Security::Malware => (
            lang::t("modgrade.malware"),
            Icon::lucide().shield_x(),
            danger,
            Color { a: 0.16, ..danger },
        ),
        Security::NotChecked | Security::Other(_) => (
            lang::t("modgrade.not_checked"),
            Icon::lucide().shield_question_mark(),
            color::text_muted(),
            rgb!(255, 255, 255, 6%),
        ),
    }
}

/// The badge for `grade` of the mod `file_name`, with its panel open when `open`.
pub fn badge<'a>(file_name: &str, grade: &'a Grade, open: bool) -> Element<'a, Message> {
    let (label, icon, ink, fill) = look(&grade.security);
    let face = container(
        row![
            utility::icon(icon, 13.0, Some((ink, ink))),
            Text::new(label).size(11).font(fonts::Inter::SEMI_BOLD).color(ink),
        ]
        .spacing(5)
        .align_y(alignment::Vertical::Center),
    )
    .padding(Padding::new(0.0).left(8).right(9).top(4).bottom(4))
    .style(move |_| container::Style {
        background: Some(Background::Color(fill)),
        border: Border {
            radius: 999.0.into(),
            width: if open { 1.0 } else { 0.0 },
            color: ink,
        },
        ..container::Style::default()
    });
    let content: Element<'a, Message> = if open { details(grade) } else { Space::new().into() };
    Popover::new(face, content)
        .open(open)
        .on_toggle(Message::GradeToggle(file_name.to_owned()))
        .on_dismiss(Message::GradeDismiss)
        .into()
}

/// The panel: what the result means, the reasons, the coverage and the check date, and the link to Modgrade.
fn details(grade: &Grade) -> Element<'_, Message> {
    let (label, icon, ink, _) = look(&grade.security);
    let mut body = column![
        row![
            utility::icon(icon, 16.0, Some((ink, ink))),
            Text::new(lang::t_with("modgrade.title", &[("result", label)]))
                .size(13)
                .font(fonts::Inter::SEMI_BOLD)
                .color(color::text_headline()),
        ]
        .spacing(8)
        .align_y(alignment::Vertical::Center),
        small(meaning(grade), color::text_default()),
    ]
    .spacing(10)
    .width(PANEL_WIDTH);
    if let Some(project) = &grade.project {
        for reason in &project.reasons {
            body = body.push(small(format!("• {}", reason_text(reason)), color::text_default()));
        }
        if grade.security == Security::Malware {
            let platforms = project.malware_platforms.join(", ");
            if !platforms.is_empty() {
                body = body.push(small(lang::t_with("modgrade.platforms", &[("platforms", platforms.as_str())]), ink));
            }
            if project.malware_scope.as_deref() == Some("some_files") && !grade.for_file {
                body = body.push(small(lang::t("modgrade.some_files"), color::text_muted()));
            }
        }
        if let Some(coverage) = &project.coverage {
            let checked = coverage.checked.to_string();
            let total = coverage.latest_files.to_string();
            body = body.push(small(
                lang::t_with("modgrade.coverage", &[("checked", checked.as_str()), ("total", total.as_str())]),
                color::text_muted(),
            ));
        }
        if let Some(date) = project.checked_at.as_deref().and_then(|at| DateTime::parse_from_rfc3339(at).ok()) {
            let day = date.format("%Y-%m-%d").to_string();
            body = body.push(small(lang::t_with("modgrade.checked_at", &[("date", day.as_str())]), color::text_muted()));
        }
        body = body.push(small(
            if grade.for_file {
                lang::t("modgrade.for_file")
            } else {
                lang::t("modgrade.for_project")
            },
            color::text_placeholder(),
        ));
        // The link goes to this exact file when Modgrade checked it, and to the project otherwise, saying why.
        let (label, url) = match &grade.file {
            FileCheck::Checked(page) => (lang::t("modgrade.view_file"), page.clone()),
            FileCheck::NotChecked => {
                body = body.push(small(lang::t("modgrade.file_not_checked"), color::amber()));
                (lang::t("modgrade.view_project"), project.url.clone())
            }
            FileCheck::NotScanned => {
                body = body.push(small(lang::t("modgrade.file_not_scanned"), color::amber()));
                (lang::t("modgrade.view_project"), project.url.clone())
            }
        };
        body = body.push(TextButton::labeled_icon(Icon::lucide().external_link(), label, Variant::Ghost).on_press(Message::GradeOpen(url)));
    }
    // A solid surface at a fixed width, as the runs panel has, so the rows underneath never show through.
    container(body)
        .padding(14)
        .width(PANEL_WIDTH + 28.0)
        .style(|_| container::Style {
            background: Some(Background::Color(color::surface_bg3())),
            border: Border {
                radius: 12.0.into(),
                width: 1.0,
                color: color::surface_line_strong(),
            },
            shadow: Shadow {
                color: rgb!(0, 0, 0, 45%),
                offset: Vector::new(0.0, 10.0),
                blur_radius: crate::app::theme::blur(28.0),
            },
            ..container::Style::default()
        })
        .into()
}

/// What a result means, in a sentence.
fn meaning(grade: &Grade) -> String {
    let key = match grade.security {
        Security::Passed => "modgrade.passed_meaning",
        Security::Warning => "modgrade.warning_meaning",
        Security::Malware if grade.confirmed => "modgrade.malware_confirmed",
        Security::Malware => "modgrade.malware_meaning",
        Security::NotChecked | Security::Other(_) => "modgrade.not_checked_meaning",
    };
    lang::t(key).to_owned()
}

/// A reason code as a sentence. Modgrade adds codes over time, and a code this launcher does not know reads as a generic
/// warning, as Modgrade asks.
pub fn reason_text(code: &str) -> &'static str {
    match code {
        "steals_logins" => lang::t("modgrade.reason.steals_logins"),
        "runs_downloaded_code" => lang::t("modgrade.reason.runs_downloaded_code"),
        "installs_program" => lang::t("modgrade.reason.installs_program"),
        "remote_control" => lang::t("modgrade.reason.remote_control"),
        "miner" => lang::t("modgrade.reason.miner"),
        "swaps_crypto_addresses" => lang::t("modgrade.reason.swaps_crypto_addresses"),
        "starts_at_login" => lang::t("modgrade.reason.starts_at_login"),
        "known_malware" => lang::t("modgrade.reason.known_malware"),
        "reads_login_data" => lang::t("modgrade.reason.reads_login_data"),
        "sends_session_token" => lang::t("modgrade.reason.sends_session_token"),
        "names_startup_places" => lang::t("modgrade.reason.names_startup_places"),
        "reads_clipboard_crypto" => lang::t("modgrade.reason.reads_clipboard_crypto"),
        "loads_code_at_start" => lang::t("modgrade.reason.loads_code_at_start"),
        "matches_security_report" => lang::t("modgrade.reason.matches_security_report"),
        "disguised_file" => lang::t("modgrade.reason.disguised_file"),
        "replaced_program" => lang::t("modgrade.reason.replaced_program"),
        "licence_unlocked_code" => lang::t("modgrade.reason.licence_unlocked_code"),
        "records_and_clipboard" => lang::t("modgrade.reason.records_and_clipboard"),
        "downloads_code_http" => lang::t("modgrade.reason.downloads_code_http"),
        "downloads_and_runs_code" => lang::t("modgrade.reason.downloads_and_runs_code"),
        "sends_ip_address" => lang::t("modgrade.reason.sends_ip_address"),
        "hidden_address" => lang::t("modgrade.reason.hidden_address"),
        "discord_webhook" => lang::t("modgrade.reason.discord_webhook"),
        "reads_browser_history" => lang::t("modgrade.reason.reads_browser_history"),
        "sends_screenshots" => lang::t("modgrade.reason.sends_screenshots"),
        "sends_clipboard" => lang::t("modgrade.reason.sends_clipboard"),
        "sends_computer_id" => lang::t("modgrade.reason.sends_computer_id"),
        "sends_computer_names" => lang::t("modgrade.reason.sends_computer_names"),
        "data_collection_site" => lang::t("modgrade.reason.data_collection_site"),
        "sends_hardware_names" => lang::t("modgrade.reason.sends_hardware_names"),
        "starts_other_programs" => lang::t("modgrade.reason.starts_other_programs"),
        "hidden_address_risky_action" => lang::t("modgrade.reason.hidden_address_risky_action"),
        "browser_disguised_downloads" => lang::t("modgrade.reason.browser_disguised_downloads"),
        "remote_script_debugger" => lang::t("modgrade.reason.remote_script_debugger"),
        "checks_test_machine" => lang::t("modgrade.reason.checks_test_machine"),
        "webcam_and_ip_lookup" => lang::t("modgrade.reason.webcam_and_ip_lookup"),
        "risky_native_library" => lang::t("modgrade.reason.risky_native_library"),
        _ => lang::t("modgrade.reason.other"),
    }
}

fn small(text: impl Into<String>, ink: Color) -> Element<'static, Message> {
    Text::new(text.into()).size(12).font(fonts::Inter::REGULAR).color(ink).into()
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/mods/grade.rs"]
mod tests;
