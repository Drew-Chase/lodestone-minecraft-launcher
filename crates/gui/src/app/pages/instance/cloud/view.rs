//! The Cloud tab's layout: the sign-in prompt, the cloud copies to link to, or the linked copy's status, actions and requests.

use iced::widget::{Space, Text, column, container, row, text_input};
use iced::{Element, Fill, Length, Padding, alignment};
use lodestone_api::model::Instance as CloudInstance;

use super::{Load, Message, State};
use crate::app::cloud::link::{LinkRole, Standing, standing};
use crate::app::components::ProgressBar;
use crate::app::components::chip::{chip, chip_row};
use crate::app::components::{TextButton, input, panel};
use crate::app::lang;
use crate::app::pages::instance::format::format_bytes as size;
use crate::app::theme::{color, fonts};

impl State {
    /// The tab.
    pub fn view(&self) -> Element<'_, Message> {
        if !self.account.signed_in {
            return signed_out();
        }
        let mut page = column![].spacing(18).width(Fill);
        match &self.link {
            None => page = page.push(self.unlinked()),
            Some(_) => {
                page = page.push(self.status());
                if let Some(form) = self.proposal_form() {
                    page = page.push(form);
                }
                page = page.push(self.requests_panel());
            }
        }
        page.into()
    }

    /// The choices for an instance with no link: a new cloud copy, or one the account owns or was given.
    fn unlinked(&self) -> Element<'_, Message> {
        let create = TextButton::primary(lang::t("cloud.create")).on_press_maybe((!self.busy()).then_some(Message::Create));
        let mut body = column![
            heading(lang::t("cloud.heading")),
            muted(lang::t("cloud.unlinked")),
            row![create].spacing(10),
        ]
        .spacing(10);
        if let Some(notice) = &self.notice {
            body = body.push(muted(notice.clone()));
        }
        body = body.push(panel::hairline());
        body = body.push(subheading(lang::t("cloud.existing")));
        body = body.push(match &self.choices {
            Load::Idle | Load::Loading => muted(lang::t("cloud.loading")),
            Load::Failed(error) => retry(error),
            Load::Ready(choices) if choices.is_empty() => muted(lang::t("cloud.no_choices")),
            Load::Ready(choices) => column(choices.iter().map(|choice| self.choice_row(choice))).spacing(8).into(),
        });
        panel::panel_with_padding(body, Padding::new(18.0))
    }

    /// One cloud copy the instance may link to.
    fn choice_row<'a>(&self, choice: &'a CloudInstance) -> Element<'a, Message> {
        let owner = choice.owner.username.as_deref().unwrap_or("?");
        let facts = match &choice.latest_version {
            Some(version) => lang::t_with(
                "cloud.choice_facts",
                &[
                    ("owner", owner),
                    ("files", version.file_count.to_string().as_str()),
                    ("size", size(version.total_bytes).as_str()),
                ],
            ),
            None => lang::t_with("cloud.choice_empty", &[("owner", owner)]),
        };
        row![
            column![
                Text::new(choice.name.as_str())
                    .size(14)
                    .font(fonts::Inter::SEMI_BOLD)
                    .color(color::text_headline()),
                Text::new(facts).size(12).color(color::text_muted()),
            ]
            .spacing(2)
            .width(Fill),
            chip(role_label(LinkRole::from_api(choice.role))),
            TextButton::ghost(lang::t("cloud.link")).on_press_maybe((!self.busy()).then_some(Message::Link(choice.id))),
        ]
        .spacing(12)
        .align_y(alignment::Vertical::Center)
        .into()
    }

    /// The linked copy: its name and role, how this computer stands against it, and the actions the role allows.
    fn status(&self) -> Element<'_, Message> {
        let Some(link) = &self.link else {
            return Space::new().into();
        };
        let latest = match &self.remote {
            Load::Ready(remote) => remote.latest_version.as_ref(),
            _ => None,
        };
        let line = match &self.remote {
            Load::Idle | Load::Loading => lang::t("cloud.checking").to_owned(),
            Load::Failed(error) => error.clone(),
            Load::Ready(_) => match standing(link.base_version_id, latest.map(|version| version.id)) {
                Standing::Empty => lang::t("cloud.standing.empty").to_owned(),
                Standing::UpToDate => lang::t("cloud.standing.up_to_date").to_owned(),
                Standing::Behind => lang::t_with(
                    "cloud.standing.behind",
                    &[("version", latest.map(|version| version.id.to_string()).unwrap_or_default().as_str())],
                ),
            },
        };
        let synced = match link.last_synced_at.and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0)) {
            Some(at) => lang::t_with(
                "cloud.synced_at",
                &[("time", at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string().as_str())],
            ),
            None => lang::t("cloud.never_synced").to_owned(),
        };

        let frozen = match &self.remote {
            Load::Ready(remote) if remote.frozen => Some(remote.deletes_at.as_deref()),
            _ => None,
        };
        let idle = !self.busy();
        let mut actions = row![].spacing(10);
        if link.role.pushes() && frozen.is_none() {
            actions = actions.push(TextButton::primary(lang::t("cloud.push")).on_press_maybe(idle.then_some(Message::Push)));
        }
        if latest.is_some() {
            actions = actions.push(TextButton::ghost(lang::t("cloud.pull")).on_press_maybe(idle.then_some(Message::Pull)));
        }
        if link.role.proposes() && frozen.is_none() {
            let open = idle && self.proposal.is_none();
            actions = actions.push(TextButton::ghost(lang::t("cloud.propose_changes")).on_press_maybe(open.then_some(Message::Propose(None))));
        }
        actions = actions.push(Space::new().width(Fill));
        actions = actions.push(TextButton::ghost(lang::t("cloud.refresh")).on_press_maybe(idle.then_some(Message::Refresh)));
        actions = actions.push(TextButton::ghost(lang::t("cloud.unlink")).on_press_maybe(idle.then_some(Message::Unlink)));

        let mut body = column![
            row![
                heading(link.name.clone()),
                Space::new().width(Fill),
                chip_row(vec![chip(role_label(link.role))])
            ]
            .align_y(alignment::Vertical::Center),
            Text::new(line).size(15).font(fonts::Inter::SEMI_BOLD).color(color::text_headline()),
            muted(synced),
            actions,
        ]
        .spacing(10);
        if let Some(deletes_at) = frozen {
            body = body.push(muted(frozen_line(deletes_at)));
        }
        if let Some(job) = &self.job {
            body = body.push(
                row![
                    column![
                        muted(job.label.clone()),
                        ProgressBar::new(job.fraction.unwrap_or(0.0))
                            .indeterminate(job.fraction.is_none())
                            .width(Fill)
                    ]
                    .spacing(6)
                    .width(Fill),
                    TextButton::ghost(lang::t("cloud.cancel")).on_press(Message::Cancel),
                ]
                .spacing(12)
                .align_y(alignment::Vertical::Center),
            );
        }
        if let Some(notice) = &self.notice {
            body = body.push(muted(notice.clone()));
        }
        panel::panel_with_padding(body, Padding::new(18.0))
    }

    /// The form that opens a request, or sends one a new proposal.
    fn proposal_form(&self) -> Option<Element<'_, Message>> {
        let form = self.proposal.as_ref()?;
        let title = match form.update_of {
            Some(id) => lang::t_with("cloud.propose.update_heading", &[("id", id.to_string().as_str())]),
            None => lang::t("cloud.propose.heading").to_owned(),
        };
        let ready = !form.title.trim().is_empty() && !self.busy();
        Some(panel::panel_with_padding(
            column![
                heading(title),
                muted(lang::t("cloud.propose.explain")),
                text_input(lang::t("cloud.propose.title"), &form.title)
                    .on_input(Message::Title)
                    .padding(10)
                    .style(input::style),
                text_input(lang::t("cloud.propose.description"), &form.description)
                    .on_input(Message::Description)
                    .padding(10)
                    .style(input::style),
                row![
                    TextButton::primary(lang::t("cloud.propose.send")).on_press_maybe(ready.then_some(Message::SubmitProposal)),
                    TextButton::ghost(lang::t("cloud.cancel")).on_press(Message::CancelProposal),
                ]
                .spacing(10),
            ]
            .spacing(10),
            Padding::new(18.0),
        ))
    }
}

/// The tab while no Lodestone account is signed in.
fn signed_out<'a>() -> Element<'a, Message> {
    panel::panel_with_padding(
        column![
            heading(lang::t("cloud.heading")),
            muted(lang::t("cloud.signed_out")),
            TextButton::primary(lang::t("cloud.sign_in")).on_press(Message::SignIn),
        ]
        .spacing(10),
        Padding::new(18.0),
    )
}

pub(super) fn role_label(role: LinkRole) -> String {
    match role {
        LinkRole::Owner => lang::t("cloud.role.owner"),
        LinkRole::Editor => lang::t("cloud.role.editor"),
        LinkRole::Viewer => lang::t("cloud.role.viewer"),
    }
    .to_owned()
}

pub(super) fn heading<'a>(text: impl Into<String>) -> Element<'a, Message> {
    Text::new(text.into())
        .size(18)
        .font(fonts::Inter::SEMI_BOLD)
        .color(color::text_headline())
        .into()
}

pub(super) fn subheading<'a>(text: impl Into<String>) -> Element<'a, Message> {
    Text::new(text.into())
        .size(11)
        .font(fonts::JetBrainsMono::REGULAR)
        .color(color::text_placeholder())
        .into()
}

pub(super) fn muted<'a>(text: impl Into<String>) -> Element<'a, Message> {
    Text::new(text.into()).size(13).color(color::text_muted()).into()
}

pub(super) fn retry<'a>(error: &str) -> Element<'a, Message> {
    column![
        muted(error.to_owned()),
        TextButton::ghost(lang::t("cloud.retry")).on_press(Message::Refresh)
    ]
    .spacing(8)
    .into()
}

/// A fixed-width cell, for the request table's columns.
pub(super) fn cell<'a>(content: impl Into<Element<'a, Message>>, width: f32) -> Element<'a, Message> {
    container(content).width(Length::Fixed(width)).into()
}

/// The note on a frozen cloud copy, with the day it is deleted when the server named one.
fn frozen_line(deletes_at: Option<&str>) -> String {
    match deletes_at.and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()) {
        Some(at) => lang::t_with(
            "cloud.frozen_until",
            &[("date", at.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string().as_str())],
        ),
        None => lang::t("cloud.frozen").to_owned(),
    }
}
