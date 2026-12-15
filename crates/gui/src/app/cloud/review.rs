//! The root's side of the change requests on the Cloud tab: the list, one request in full, comments, reviews, closing and the owner's
//! merge, with its conflict choices.

use iced::Task;
use lodestone_api::model::{RequestStatus, Resolution};
use lodestone_api::{Error, ErrorCode};
use tracing::info;

use super::actions::{api, load};
use super::{Failure, MergeFailure, Message};
use crate::app::LodestoneLauncher;
use crate::app::lang;
use crate::app::message::LodestoneAppMessage;
use crate::app::pages::instance::cloud::{Conflict, Load, Message as TabMessage};
use crate::app::pages::library::instance::Instance;

/// What a request action does.
#[derive(Debug, Clone, Copy)]
enum Action {
    Close,
    Reopen,
}

impl LodestoneLauncher {
    /// Reads the instance's open requests.
    pub(super) fn read_requests(&mut self, instance_id: &str, cloud_id: u64) -> Task<LodestoneAppMessage> {
        self.instance_page.cloud_mut().set_requests(Load::Loading);
        let (tokens, id) = (self.lodestone.tokens(), instance_id.to_owned());
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                api()
                    .change_requests(&token, cloud_id, RequestStatus::Open)
                    .await
                    .map_err(|error| Failure::from_api(&error))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Requests {
                    instance_id: id.clone(),
                    result,
                })
            },
        )
    }

    /// Carries out a request action from the tab.
    pub(super) fn review(&mut self, instance: &Instance, message: TabMessage) -> Task<LodestoneAppMessage> {
        let Some(cloud_id) = self.cloud.link(&instance.id).map(|link| link.cloud_id) else {
            return Task::none();
        };
        let shown = self
            .instance_page
            .cloud_mut()
            .detail()
            .map(|detail| (detail.id, detail.comment.clone(), detail.conflict.clone()));
        match message {
            TabMessage::OpenRequest(request_id) => {
                self.instance_page.cloud_mut().open_detail(request_id);
                self.read_detail(&instance.id, cloud_id, request_id)
            }
            TabMessage::PostComment => {
                let Some((request_id, comment, _)) = shown else {
                    return Task::none();
                };
                let body = comment.trim().to_owned();
                if body.is_empty() {
                    return Task::none();
                }
                self.instance_page.cloud_mut().clear_comment();
                self.request_call(&instance.id, request_id, move |client, token| async move {
                    client.comment(&token, cloud_id, request_id, &body).await.map(drop)
                })
            }
            TabMessage::DeleteComment(comment_id) => {
                let Some((request_id, ..)) = shown else {
                    return Task::none();
                };
                self.request_call(&instance.id, request_id, move |client, token| async move {
                    client.delete_comment(&token, cloud_id, request_id, comment_id).await
                })
            }
            TabMessage::CloseRequest | TabMessage::ReopenRequest => {
                let Some((request_id, ..)) = shown else {
                    return Task::none();
                };
                let action = if matches!(message, TabMessage::CloseRequest) {
                    Action::Close
                } else {
                    Action::Reopen
                };
                self.request_call(&instance.id, request_id, move |client, token| async move {
                    match action {
                        Action::Close => client.close_request(&token, cloud_id, request_id).await.map(drop),
                        Action::Reopen => client.reopen_request(&token, cloud_id, request_id).await.map(drop),
                    }
                })
            }
            TabMessage::Review(state) => {
                let Some((request_id, comment, _)) = shown else {
                    return Task::none();
                };
                // Text in the comment box goes with the review as its note, as it does on a code review.
                let note = Some(comment.trim().to_owned()).filter(|note| !note.is_empty());
                if note.is_some() {
                    self.instance_page.cloud_mut().clear_comment();
                }
                self.request_call(&instance.id, request_id, move |client, token| async move {
                    client
                        .review_request(&token, cloud_id, request_id, state, note.as_deref())
                        .await
                        .map(drop)
                })
            }
            TabMessage::WithdrawReview => {
                let Some((request_id, ..)) = shown else {
                    return Task::none();
                };
                self.request_call(&instance.id, request_id, move |client, token| async move {
                    client.withdraw_review(&token, cloud_id, request_id).await
                })
            }
            TabMessage::Merge => {
                let Some((request_id, _, conflict)) = shown else {
                    return Task::none();
                };
                let resolution = match &conflict {
                    Some(conflict) => match conflict.resolution() {
                        Some(resolution) => Some(resolution),
                        None => return Task::none(),
                    },
                    None => None,
                };
                self.merge(&instance.id, cloud_id, request_id, resolution)
            }
            _ => Task::none(),
        }
    }

    /// Applies an answer about requests.
    pub(super) fn review_answer(&mut self, message: Message) -> Task<LodestoneAppMessage> {
        let shown = self.instance_page.instance().map(|instance| instance.id.clone());
        let on_screen = |id: &str| shown.as_deref() == Some(id);
        match message {
            Message::Requests { instance_id, result } => {
                let ended = matches!(result, Err(Failure::SignedOut));
                if on_screen(&instance_id) {
                    self.instance_page.cloud_mut().set_requests(load(result));
                }
                if ended { self.session_ended() } else { Task::none() }
            }
            Message::Detail {
                instance_id,
                request_id,
                result,
            } => {
                if on_screen(&instance_id) {
                    self.instance_page.cloud_mut().set_detail(request_id, load(result));
                }
                Task::none()
            }
            Message::Changed {
                instance_id,
                request_id,
                result,
            } => match result {
                Ok(()) => self.reread_request(&instance_id, request_id),
                Err(failure) => self.cloud_failed(&instance_id, &failure),
            },
            Message::Merged {
                instance_id,
                request_id,
                result,
            } => {
                self.cloud.end_job(&instance_id);
                if on_screen(&instance_id) {
                    self.instance_page.cloud_mut().set_job(None);
                }
                match result {
                    Ok(merged) => {
                        info!("Merged change request {request_id} as version {}", merged.version.id);
                        if on_screen(&instance_id) {
                            let tab = self.instance_page.cloud_mut();
                            tab.set_conflict(request_id, None);
                            tab.set_notice(Some(lang::t_with("cloud.merged", &[("version", merged.version.id.to_string().as_str())])));
                        }
                        // The owner's copy is now behind the merged version, so the next push must pull it first.
                        self.reread_request(&instance_id, request_id)
                    }
                    Err(MergeFailure::Conflict { paths, game }) => {
                        if on_screen(&instance_id) {
                            let tab = self.instance_page.cloud_mut();
                            tab.set_conflict(request_id, Some(Conflict::new(paths, game)));
                            tab.set_notice(Some(lang::t("cloud.conflict.found").to_owned()));
                        }
                        Task::none()
                    }
                    Err(MergeFailure::Failed(failure)) => self.cloud_failed(&instance_id, &failure),
                }
            }
            _ => Task::none(),
        }
    }

    fn read_detail(&mut self, instance_id: &str, cloud_id: u64, request_id: u64) -> Task<LodestoneAppMessage> {
        let (tokens, id) = (self.lodestone.tokens(), instance_id.to_owned());
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                api()
                    .change_request(&token, cloud_id, request_id)
                    .await
                    .map(Box::new)
                    .map_err(|error| Failure::from_api(&error))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Detail {
                    instance_id: id.clone(),
                    request_id,
                    result,
                })
            },
        )
    }

    /// Reads the request and the list again after a change, and the cloud copy, whose head a merge moves.
    fn reread_request(&mut self, instance_id: &str, request_id: u64) -> Task<LodestoneAppMessage> {
        let on_screen = self.instance_page.instance().is_some_and(|shown| shown.id == instance_id);
        let Some(cloud_id) = self.cloud.link(instance_id).map(|link| link.cloud_id).filter(|_| on_screen) else {
            return Task::none();
        };
        Task::batch([
            self.read_detail(instance_id, cloud_id, request_id),
            self.read_requests(instance_id, cloud_id),
            self.read_remote(instance_id, cloud_id),
        ])
    }

    /// Runs one request call and reports it as [`Message::Changed`].
    fn request_call<F, Fut>(&mut self, instance_id: &str, request_id: u64, call: F) -> Task<LodestoneAppMessage>
    where
        F: FnOnce(lodestone_api::Client, String) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(), Error>> + Send + 'static,
    {
        let (tokens, id) = (self.lodestone.tokens(), instance_id.to_owned());
        Task::perform(
            async move {
                let token = tokens.access_token().await.map_err(Failure::from_token)?;
                call(api(), token).await.map_err(|error| Failure::from_api(&error))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Changed {
                    instance_id: id.clone(),
                    request_id,
                    result,
                })
            },
        )
    }

    /// Merges the request, with the owner's `resolution` when it conflicted before.
    fn merge(&mut self, instance_id: &str, cloud_id: u64, request_id: u64, resolution: Option<Resolution>) -> Task<LodestoneAppMessage> {
        if self.cloud.start_job(instance_id).is_none() {
            return Task::none();
        }
        self.instance_page.cloud_mut().set_job(Some(crate::app::pages::instance::cloud::Job {
            label: lang::t("cloud.job.merging").to_owned(),
            fraction: None,
        }));
        let (tokens, id) = (self.lodestone.tokens(), instance_id.to_owned());
        Task::perform(
            async move {
                let token = tokens
                    .access_token()
                    .await
                    .map_err(|error| MergeFailure::Failed(Failure::from_token(error)))?;
                api()
                    .merge_request(&token, cloud_id, request_id, resolution.as_ref())
                    .await
                    .map(Box::new)
                    .map_err(|error| merge_failure(&error))
            },
            move |result| {
                LodestoneAppMessage::Cloud(Message::Merged {
                    instance_id: id.clone(),
                    request_id,
                    result,
                })
            },
        )
    }
}

/// A merge's error: its conflict, or another failure.
pub fn merge_failure(error: &Error) -> MergeFailure {
    match error {
        Error::Api {
            code: ErrorCode::MergeConflict,
            paths,
            game,
            ..
        } => MergeFailure::Conflict {
            paths: paths.clone(),
            game: *game,
        },
        other => MergeFailure::Failed(Failure::from_api(other)),
    }
}

#[cfg(test)]
#[path = "../../../tests/app/cloud/review.rs"]
mod tests;
