//! The Cloud tab's change requests: the open list, and one request in full with its diff, its comments and, for the owner, the
//! merge and the conflict choices.

use iced::widget::{Space, Text, column, row, text_input};
use iced::{Element, Fill, Padding, alignment};
use lodestone_api::model::{ChangeRequest, DiffEntry, DiffSide, RequestDetail, RequestStatus, Side};

use super::reviews::counts_line;
use super::view::{cell, heading, muted, retry, subheading};
use super::{Conflict, Load, Message, State};
use crate::app::cloud::link::LinkRole;
use crate::app::components::chip::chip;
use crate::app::components::{TextButton, input, panel};
use crate::app::lang;
use crate::app::pages::instance::format::format_bytes;
use crate::app::theme::{color, fonts};

/// How many rows each side of a diff lists before it says how many more there are.
const DIFF_ROWS: usize = 40;
const STATUS_WIDTH: f32 = 90.0;
const SIZE_WIDTH: f32 = 90.0;

impl State {
    /// The open requests, or the one opened from them.
    pub(super) fn requests_panel(&self) -> Element<'_, Message> {
        if let Some(detail) = &self.detail {
            let body = match &detail.load {
                Load::Idle | Load::Loading => muted(lang::t("cloud.loading")),
                Load::Failed(error) => column![
                    muted(error.clone()),
                    TextButton::ghost(lang::t("cloud.back")).on_press(Message::CloseDetail)
                ]
                .spacing(8)
                .into(),
                Load::Ready(loaded) => self.request(loaded, detail.comment.as_str(), detail.conflict.as_ref()),
            };
            return panel::panel_with_padding(body, Padding::new(18.0));
        }
        let list: Element<'_, Message> = match &self.requests {
            Load::Idle | Load::Loading => muted(lang::t("cloud.loading")),
            Load::Failed(error) => retry(error),
            Load::Ready(requests) if requests.is_empty() => muted(lang::t("cloud.requests.none")),
            Load::Ready(requests) => column(requests.iter().map(request_row)).spacing(6).into(),
        };
        panel::panel_with_padding(column![heading(lang::t("cloud.requests.heading")), list].spacing(10), Padding::new(18.0))
    }

    /// One request in full.
    fn request<'a>(&'a self, detail: &'a RequestDetail, comment: &'a str, conflict: Option<&'a Conflict>) -> Element<'a, Message> {
        let request = &detail.change_request;
        let author = request.author.username.as_deref().unwrap_or("?");
        let open = request.status == RequestStatus::Open;
        let idle = !self.busy();
        let owner = self.role() == Some(LinkRole::Owner);
        let author_here = self.is_author();

        let mut page = column![
            row![
                TextButton::ghost(lang::t("cloud.back")).on_press(Message::CloseDetail),
                Space::new().width(Fill),
                chip(status_label(request.status)),
            ]
            .align_y(alignment::Vertical::Center),
            heading(request.title.clone()),
            muted(lang::t_with(
                "cloud.requests.by",
                &[("author", author), ("id", request.id.to_string().as_str())]
            )),
        ]
        .spacing(10);
        if let Some(description) = request.description.as_deref().filter(|text| !text.is_empty()) {
            page = page.push(Text::new(description).size(14).color(color::text_default()));
        }
        if detail.stale {
            page = page.push(muted(lang::t("cloud.requests.stale")));
        }

        let mut actions = row![].spacing(10);
        if owner && open {
            let merge = conflict.is_none() && idle;
            actions = actions.push(TextButton::primary(lang::t("cloud.requests.merge")).on_press_maybe(merge.then_some(Message::Merge)));
        }
        if author_here && open {
            actions =
                actions.push(TextButton::ghost(lang::t("cloud.requests.update")).on_press_maybe(idle.then_some(Message::Propose(Some(request.id)))));
        }
        if (owner || author_here) && open {
            actions = actions.push(TextButton::ghost(lang::t("cloud.requests.close")).on_press_maybe(idle.then_some(Message::CloseRequest)));
        }
        if (owner || author_here) && request.status == RequestStatus::Closed {
            actions = actions.push(TextButton::ghost(lang::t("cloud.requests.reopen")).on_press_maybe(idle.then_some(Message::ReopenRequest)));
        }
        page = page.push(actions);

        if let Some(conflict) = conflict {
            page = page.push(conflict_view(conflict, idle));
        }

        page = page.push(panel::hairline());
        page = page.push(subheading(lang::t("cloud.requests.changes")));
        page = page.push(diff_view(&detail.diff.base));
        if let Some(head) = &detail.diff.head {
            page = page.push(subheading(lang::t("cloud.requests.against_head")));
            page = page.push(diff_view(head));
        }

        page = page.push(panel::hairline());
        page = page.push(self.reviews_section(detail, idle));

        page = page.push(panel::hairline());
        page = page.push(subheading(lang::t("cloud.requests.comments")));
        if detail.comments.is_empty() {
            page = page.push(muted(lang::t("cloud.requests.no_comments")));
        }
        let me = self.account.username.as_deref();
        for comment in &detail.comments {
            let name = comment.author.username.as_deref().unwrap_or("?");
            let mine = me.is_some() && comment.author.username.as_deref() == me;
            let mut head = row![
                Text::new(name).size(13).font(fonts::Inter::SEMI_BOLD).color(color::text_headline()),
                Text::new(comment.created_at.get(..10).unwrap_or(comment.created_at.as_str()))
                    .size(11)
                    .color(color::text_placeholder()),
                Space::new().width(Fill),
            ]
            .spacing(10)
            .align_y(alignment::Vertical::Center);
            if mine || owner {
                head = head.push(TextButton::ghost(lang::t("cloud.requests.delete_comment")).on_press(Message::DeleteComment(comment.id)));
            }
            page = page.push(column![head, Text::new(comment.body.as_str()).size(14).color(color::text_default())].spacing(4));
        }
        let can_post = !comment.trim().is_empty() && idle;
        page = page.push(
            row![
                text_input(lang::t("cloud.requests.comment_placeholder"), comment)
                    .on_input(Message::Comment)
                    .on_submit_maybe(can_post.then_some(Message::PostComment))
                    .padding(10)
                    .style(input::style),
                TextButton::ghost(lang::t("cloud.requests.post")).on_press_maybe(can_post.then_some(Message::PostComment)),
            ]
            .spacing(10)
            .align_y(alignment::Vertical::Center),
        );
        page.into()
    }
}

/// One row of the open list.
fn request_row(request: &ChangeRequest) -> Element<'_, Message> {
    let author = request.author.username.as_deref().unwrap_or("?");
    let mut summary = column![
        Text::new(request.title.as_str())
            .size(14)
            .font(fonts::Inter::SEMI_BOLD)
            .color(color::text_headline()),
        Text::new(lang::t_with(
            "cloud.requests.by",
            &[("author", author), ("id", request.id.to_string().as_str())]
        ))
        .size(12)
        .color(color::text_muted()),
    ]
    .spacing(2)
    .width(Fill);
    if let Some(counts) = counts_line(request.reviews) {
        summary = summary.push(Text::new(counts).size(12).color(color::text_muted()));
    }
    TextButton::content(
        row![
            summary,
            cell(chip(status_label(request.status)), STATUS_WIDTH),
            cell(
                Text::new(format_bytes(request.total_bytes)).size(12).color(color::text_muted()),
                SIZE_WIDTH
            ),
        ]
        .spacing(12)
        .align_y(alignment::Vertical::Center),
    )
    .variant(crate::app::components::button::Variant::Ghost)
    .width(Fill)
    .on_press(Message::OpenRequest(request.id))
    .into()
}

/// What one side of the diff adds, changes and removes.
fn diff_view(side: &DiffSide) -> Element<'_, Message> {
    if side.is_empty() {
        return muted(lang::t("cloud.requests.no_changes"));
    }
    let mut lines = column![].spacing(3);
    for (label, entries) in [
        (lang::t("cloud.diff.added"), &side.added),
        (lang::t("cloud.diff.changed"), &side.changed),
        (lang::t("cloud.diff.removed"), &side.removed),
    ] {
        for entry in entries.iter().take(DIFF_ROWS) {
            lines = lines.push(diff_row(label, entry));
        }
        if entries.len() > DIFF_ROWS {
            lines = lines.push(muted(lang::t_with(
                "cloud.diff.more",
                &[("count", (entries.len() - DIFF_ROWS).to_string().as_str())],
            )));
        }
    }
    lines.into()
}

fn diff_row<'a>(label: &'static str, entry: &'a DiffEntry) -> Element<'a, Message> {
    row![
        cell(
            Text::new(label)
                .size(11)
                .font(fonts::JetBrainsMono::REGULAR)
                .color(color::text_placeholder()),
            STATUS_WIDTH
        ),
        Text::new(entry.path.as_str())
            .size(13)
            .font(fonts::JetBrainsMono::REGULAR)
            .color(color::text_default())
            .width(Fill),
        cell(Text::new(format_bytes(entry.size)).size(12).color(color::text_muted()), SIZE_WIDTH),
    ]
    .spacing(12)
    .into()
}

/// The owner's side for each conflicting path, and for the game.
fn conflict_view(conflict: &Conflict, idle: bool) -> Element<'_, Message> {
    let mut lines = column![
        Text::new(lang::t("cloud.conflict.heading"))
            .size(14)
            .font(fonts::Inter::SEMI_BOLD)
            .color(color::text_headline()),
        muted(lang::t("cloud.conflict.explain")),
    ]
    .spacing(8);
    for path in &conflict.paths {
        let picked = conflict.picks.get(path).copied();
        lines = lines.push(side_row(
            Text::new(path.as_str()).size(13).font(fonts::JetBrainsMono::REGULAR).into(),
            picked,
            |side| Message::PickSide(path.clone(), side),
        ));
    }
    if conflict.game {
        lines = lines.push(side_row(
            Text::new(lang::t("cloud.conflict.game")).size(13).into(),
            conflict.game_pick,
            Message::PickGame,
        ));
    }
    let ready = conflict.resolution().is_some() && idle;
    lines = lines.push(TextButton::primary(lang::t("cloud.conflict.merge")).on_press_maybe(ready.then_some(Message::Merge)));
    panel::panel_with_padding(lines, Padding::new(14.0))
}

fn side_row<'a>(label: Element<'a, Message>, picked: Option<Side>, pick: impl Fn(Side) -> Message) -> Element<'a, Message> {
    let button = |side: Side, text: &'static str| {
        let button = if picked == Some(side) {
            TextButton::primary(text)
        } else {
            TextButton::ghost(text)
        };
        button.on_press(pick(side))
    };
    row![
        iced::widget::container(label).width(Fill),
        button(Side::Head, lang::t("cloud.conflict.keep_head")),
        button(Side::Request, lang::t("cloud.conflict.keep_request")),
    ]
    .spacing(8)
    .align_y(alignment::Vertical::Center)
    .into()
}

fn status_label(status: RequestStatus) -> &'static str {
    match status {
        RequestStatus::Open => lang::t("cloud.status.open"),
        RequestStatus::Closed => lang::t("cloud.status.closed"),
        RequestStatus::Merged => lang::t("cloud.status.merged"),
        RequestStatus::Unknown => lang::t("cloud.status.unknown"),
    }
}
