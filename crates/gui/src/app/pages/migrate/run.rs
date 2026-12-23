//! The Update step: the migration's progress from the download queue, and then how it ended.

use iced::widget::{column, container, row, text};
use iced::{Element, Fill};

use super::{MARGIN, Message, Outcome, State};
use crate::app::components::{ProgressBar, TextButton, typography};
use crate::app::downloads::{Job, JobState};
use crate::app::install::Stage;
use crate::app::lang;
use crate::app::pages::library::instance::Instance;
use crate::app::theme::{color, fonts};

pub fn view<'a>(state: &'a State, instance: &'a Instance, job: Option<&'a Job>) -> Element<'a, Message> {
    let version = state.version.as_deref().unwrap_or_default();
    let names = [("name", instance.name.as_str()), ("version", version)];
    let content = match &state.outcome {
        None => progress(lang::t_with("migrate.run.title", &names), job),
        Some(Outcome::Done { updated, added, disabled }) => {
            let mut lines = column![].spacing(8);
            for (key, count) in [
                ("migrate.done.updated", *updated),
                ("migrate.done.added", *added),
                ("migrate.done.disabled", *disabled),
            ] {
                if count > 0 {
                    lines = lines.push(typography::body(lang::t_count(key, count)).color(color::text_default()));
                }
            }
            column![
                typography::h2(lang::t_with("migrate.done.title", &names)),
                lines,
                row![
                    TextButton::primary(lang::t("migrate.done.play")).on_press(Message::Play),
                    TextButton::ghost(lang::t("migrate.done.open")).on_press(Message::OpenInstance),
                ]
                .spacing(12),
            ]
            .spacing(18)
            .into()
        }
        Some(Outcome::Failed(error)) => column![
            typography::h2(lang::t("migrate.failed.title")),
            typography::body(error.clone()).color(color::text_default()),
            typography::small(lang::t("migrate.failed.body")).color(color::text_muted()),
            row![
                TextButton::primary(lang::t("migrate.failed.again")).on_press(Message::Retry),
                TextButton::ghost(lang::t("migrate.done.open")).on_press(Message::OpenInstance),
            ]
            .spacing(12),
        ]
        .spacing(14)
        .into(),
    };
    container(container(content).max_width(620).width(Fill))
        .center_x(Fill)
        .center_y(Fill)
        .padding(MARGIN)
        .into()
}

fn progress<'a>(title: String, job: Option<&'a Job>) -> Element<'a, Message> {
    let progress = job.and_then(|job| job.progress.as_ref());
    let fraction = progress.and_then(|progress| progress.fraction);
    let stage = match job.map(|job| &job.state) {
        Some(JobState::Queued) => lang::t("migrate.run.queued"),
        _ => progress.map_or_else(|| lang::t("downloads.starting"), |progress| progress.stage.label()),
    };
    // Once the instance is being written the job is not stopped any more.
    let writing = progress.is_some_and(|progress| matches!(progress.stage, Stage::Apply | Stage::Finish));
    let detail = progress.map(|progress| progress.detail.clone()).unwrap_or_default();
    column![
        typography::h2(title),
        typography::body(stage).color(color::text_default()),
        ProgressBar::new(fraction.unwrap_or(0.0)).indeterminate(fraction.is_none()).width(Fill),
        text(detail)
            .size(11.5)
            .font(fonts::JetBrainsMono::REGULAR)
            .color(color::text_muted())
            .wrapping(iced::widget::text::Wrapping::None),
        typography::small(lang::t("migrate.run.leave_hint")).color(color::text_muted()),
        row![
            TextButton::ghost(lang::t("migrate.run.leave")).on_press(Message::Leave),
            TextButton::ghost(lang::t("migrate.run.stop"))
                .on_press(Message::CancelJob)
                .disabled(writing),
        ]
        .spacing(12),
    ]
    .spacing(14)
    .into()
}
