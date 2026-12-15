//! Reviews on the Cloud tab: what each reviewer said of the request shown, the account's own review buttons, and the counts
//! on the open list.

use iced::widget::{Space, Text, column, row};
use iced::{Element, Fill, alignment};
use lodestone_api::model::{RequestDetail, RequestStatus, Review, ReviewCounts, ReviewState};

use super::view::{muted, subheading};
use super::{Load, Message, State};
use crate::app::cloud::link::LinkRole;
use crate::app::components::TextButton;
use crate::app::components::chip::chip;
use crate::app::lang;
use crate::app::theme::{color, fonts};

impl State {
    /// The signed-in account's review of the request shown.
    pub fn my_review(&self) -> Option<&Review> {
        let name = self.account.username.as_deref()?;
        match &self.detail.as_ref()?.load {
            Load::Ready(detail) => detail.reviews.iter().find(|review| review.author.username.as_deref() == Some(name)),
            _ => None,
        }
    }

    /// True when the account may review the request shown: an owner or editor who did not write it, while it is open.
    pub fn can_review(&self) -> bool {
        let writer = matches!(self.role(), Some(LinkRole::Owner | LinkRole::Editor));
        let open = matches!(
            self.detail.as_ref().map(|detail| &detail.load),
            Some(Load::Ready(detail)) if detail.change_request.status == RequestStatus::Open
        );
        writer && open && !self.is_author()
    }

    /// The reviews of the request shown, and the account's own review buttons when it may review.
    pub(super) fn reviews_section<'a>(&'a self, detail: &'a RequestDetail, idle: bool) -> Element<'a, Message> {
        let mut section = column![subheading(lang::t("cloud.review.heading"))].spacing(8);
        if detail.reviews.is_empty() {
            section = section.push(muted(lang::t("cloud.review.none")));
        }
        for review in &detail.reviews {
            section = section.push(review_row(review));
        }

        if self.can_review() {
            let current = self.my_review().filter(|review| !review.stale).map(|review| review.state);
            let button = |state: ReviewState, label: &'static str| {
                let button = if current == Some(state) {
                    TextButton::primary(label)
                } else {
                    TextButton::ghost(label)
                };
                button.on_press_maybe(idle.then_some(Message::Review(state)))
            };
            let mut buttons = row![
                button(ReviewState::Approved, lang::t("cloud.review.approve")),
                button(ReviewState::ChangesRequested, lang::t("cloud.review.request_changes")),
            ]
            .spacing(10);
            if self.my_review().is_some() {
                buttons = buttons.push(TextButton::ghost(lang::t("cloud.review.withdraw")).on_press_maybe(idle.then_some(Message::WithdrawReview)));
            }
            section = section.push(buttons).push(muted(lang::t("cloud.review.hint")));
        }
        section.into()
    }
}

/// One reviewer's review: who, what they decided, whether it predates the latest proposal, and their note.
fn review_row(review: &Review) -> Element<'_, Message> {
    let mut head = row![
        Text::new(review.author.username.as_deref().unwrap_or("?"))
            .size(13)
            .font(fonts::Inter::SEMI_BOLD)
            .color(color::text_headline()),
        chip(state_label(review.state)),
    ]
    .spacing(10)
    .align_y(alignment::Vertical::Center);
    if review.stale {
        head = head.push(Text::new(lang::t("cloud.review.stale")).size(11).color(color::text_placeholder()));
    }
    head = head.push(Space::new().width(Fill));
    let mut lines = column![head].spacing(4);
    if let Some(body) = review.body.as_deref() {
        lines = lines.push(Text::new(body).size(14).color(color::text_default()));
    }
    lines.into()
}

/// The list row's line of current review counts, or `None` when nobody has reviewed the current proposal.
pub(super) fn counts_line(counts: ReviewCounts) -> Option<String> {
    let mut parts = Vec::new();
    if counts.approved > 0 {
        parts.push(lang::t_with(
            "cloud.review.count_approved",
            &[("count", counts.approved.to_string().as_str())],
        ));
    }
    if counts.changes_requested > 0 {
        parts.push(lang::t_with(
            "cloud.review.count_changes",
            &[("count", counts.changes_requested.to_string().as_str())],
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn state_label(state: ReviewState) -> &'static str {
    match state {
        ReviewState::Approved => lang::t("cloud.review.approved"),
        ReviewState::ChangesRequested => lang::t("cloud.review.changes_requested"),
        ReviewState::Unknown => lang::t("cloud.review.unknown"),
    }
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/cloud/reviews.rs"]
mod tests;
