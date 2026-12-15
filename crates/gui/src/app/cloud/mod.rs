//! Cloud sync: an instance's versions on the Lodestone website. Each instance can link to one cloud copy ([`link`]). The owner
//! pushes new versions ([`push`]), mirrors pull them ([`pull`]), and editors propose changes as requests that the owner reviews and
//! merges. The instance page's Cloud tab shows it; the root carries out what the tab asks ([`actions`], [`review`]).

mod actions;
pub mod link;
pub mod pull;
pub mod push;
mod review;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lodestone_api::model::{ChangeRequest, Committed, Instance as CloudInstance, Merged, RequestDetail};
use lodestone_api::{Error, ErrorCode};

use self::link::CloudLink;
use self::pull::{PullError, PullProgress, Pulled};
use self::push::{PushError, PushProgress};
use crate::app::lang;
use crate::app::lodestone_account::tokens::TokenError;
use crate::app::pages::library::instance::Instance;

/// The links, the cloud copies as last read, and the jobs under way, by local instance id.
#[derive(Debug, Default)]
pub struct Cloud {
    links: HashMap<String, CloudLink>,
    remote: HashMap<String, CloudInstance>,
    /// One push, pull or game switch per instance, with the flag that cancels it.
    jobs: HashMap<String, Arc<AtomicBool>>,
}

impl Cloud {
    pub fn link(&self, instance_id: &str) -> Option<&CloudLink> {
        self.links.get(instance_id)
    }

    pub fn set_links(&mut self, links: Vec<CloudLink>) {
        self.links = links.into_iter().map(|link| (link.instance_id.clone(), link)).collect();
    }

    pub fn put(&mut self, link: CloudLink) {
        self.links.insert(link.instance_id.clone(), link);
    }

    pub fn forget(&mut self, instance_id: &str) {
        self.links.remove(instance_id);
        self.remote.remove(instance_id);
    }

    /// The cloud copy as it was last read for `instance_id`.
    pub fn remote(&self, instance_id: &str) -> Option<&CloudInstance> {
        self.remote.get(instance_id)
    }

    pub fn set_remote(&mut self, instance_id: &str, remote: CloudInstance) {
        self.remote.insert(instance_id.to_owned(), remote);
    }

    /// Starts a job for `instance_id` and returns its cancel flag, or `None` while another job runs for it.
    pub fn start_job(&mut self, instance_id: &str) -> Option<Arc<AtomicBool>> {
        if self.jobs.contains_key(instance_id) {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        self.jobs.insert(instance_id.to_owned(), flag.clone());
        Some(flag)
    }

    pub fn end_job(&mut self, instance_id: &str) {
        self.jobs.remove(instance_id);
    }

    pub fn busy(&self, instance_id: &str) -> bool {
        self.jobs.contains_key(instance_id)
    }

    /// Asks the job under way for `instance_id` to stop.
    pub fn cancel(&self, instance_id: &str) {
        if let Some(flag) = self.jobs.get(instance_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

/// Why a call to the API failed, worded when it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    SignedOut,
    Unreachable,
    Api(ErrorCode),
    Other(String),
}

impl Failure {
    pub fn from_api(error: &Error) -> Self {
        match error {
            Error::Network(_) => Failure::Unreachable,
            Error::Api { .. } if error.needs_sign_in() => Failure::SignedOut,
            Error::Api { code, .. } => Failure::Api(code.clone()),
            Error::Body(error) => Failure::Other(error.to_string()),
        }
    }

    pub fn from_token(error: TokenError) -> Self {
        match error {
            TokenError::SignedOut => Failure::SignedOut,
            TokenError::Unreachable => Failure::Unreachable,
            TokenError::Other(error) => Failure::Other(error),
        }
    }

    /// The line the Cloud tab shows.
    pub fn text(&self) -> String {
        match self {
            Failure::SignedOut => lang::t("cloud.error.signed_out").to_owned(),
            Failure::Unreachable => lang::t("cloud.error.unreachable").to_owned(),
            Failure::Api(code) => api_text(code),
            Failure::Other(error) => lang::t_with("cloud.error.other", &[("error", error.as_str())]),
        }
    }
}

/// The line for an error code the API answered.
pub fn api_text(code: &ErrorCode) -> String {
    let key = match code {
        ErrorCode::PlanRequired => "cloud.error.plan_required",
        ErrorCode::InstanceFrozen => "cloud.error.instance_frozen",
        ErrorCode::EmailNotVerified => "cloud.error.email_not_verified",
        ErrorCode::QuotaExceeded => "cloud.error.quota_exceeded",
        ErrorCode::VersionConflict => "cloud.error.version_conflict",
        ErrorCode::RateLimited => "cloud.error.rate_limited",
        ErrorCode::NotFound => "cloud.error.not_found",
        ErrorCode::Forbidden => "cloud.error.forbidden",
        ErrorCode::RequestClosed => "cloud.error.request_closed",
        ErrorCode::RequestMerged => "cloud.error.request_merged",
        ErrorCode::StaleBase => "cloud.error.stale_base",
        ErrorCode::StorageUnavailable => "cloud.error.storage_unavailable",
        other => return lang::t_with("cloud.error.code", &[("code", other.as_str())]),
    };
    lang::t(key).to_owned()
}

/// The line for a push that stopped.
pub fn push_text(error: &PushError) -> String {
    match error {
        PushError::Problems(problems) => lang::t_with(
            "cloud.error.problems",
            &[(
                "paths",
                problems
                    .iter()
                    .take(3)
                    .map(|problem| problem.path.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
                    .as_str(),
            )],
        ),
        PushError::Empty => lang::t("cloud.error.empty").to_owned(),
        PushError::TooManyFiles => lang::t("cloud.error.too_many_files").to_owned(),
        PushError::VersionConflict => lang::t("cloud.error.version_conflict").to_owned(),
        PushError::QuotaExceeded => lang::t("cloud.error.quota_exceeded").to_owned(),
        PushError::PlanRequired => lang::t("cloud.error.plan_required").to_owned(),
        PushError::RateLimited { .. } => lang::t("cloud.error.rate_limited").to_owned(),
        PushError::SignedOut => lang::t("cloud.error.signed_out").to_owned(),
        PushError::NotOwner => lang::t("cloud.error.forbidden").to_owned(),
        PushError::Unreachable => lang::t("cloud.error.unreachable").to_owned(),
        PushError::Cancelled => lang::t("cloud.cancelled").to_owned(),
        PushError::Refused(code) => api_text(&ErrorCode::from_code(code)),
        other => lang::t_with("cloud.error.other", &[("error", format!("{other:?}").as_str())]),
    }
}

/// The line for a pull that stopped.
pub fn pull_text(error: &PullError) -> String {
    match error {
        PullError::Empty => lang::t("cloud.error.no_version").to_owned(),
        PullError::SignedOut => lang::t("cloud.error.signed_out").to_owned(),
        PullError::Unreachable => lang::t("cloud.error.unreachable").to_owned(),
        PullError::Unsafe(path) => lang::t_with("cloud.error.unsafe", &[("path", path.as_str())]),
        PullError::Download(error) => lang::t_with("cloud.error.download", &[("error", error.as_str())]),
        PullError::Cancelled => lang::t("cloud.cancelled").to_owned(),
        PullError::Io(error) => lang::t_with("cloud.error.other", &[("error", error.as_str())]),
        PullError::Apply(error) => lang::t_with("cloud.error.apply", &[("error", error.as_str())]),
        PullError::Api(code) => api_text(code),
    }
}

/// Why a merge did not land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeFailure {
    /// Both sides changed these paths (and the game, when `game`), so the owner must pick a side for each.
    Conflict {
        paths: Vec<String>,
        game: bool,
    },
    Failed(Failure),
}

/// What the root's cloud jobs report.
#[derive(Debug, Clone)]
pub enum Message {
    LinksLoaded(Result<Vec<CloudLink>, String>),
    /// The linked cloud copy, read again.
    Remote {
        instance_id: String,
        result: Result<Box<CloudInstance>, Failure>,
    },
    /// The cloud copies an unlinked instance may link to.
    Choices {
        instance_id: String,
        result: Result<Vec<CloudInstance>, Failure>,
    },
    /// A link was made (a new cloud copy, or an existing one) and saved.
    Linked {
        instance_id: String,
        result: Result<CloudLink, Failure>,
    },
    /// A link write landed, or failed.
    Saved(Result<(), String>),
    PushProgress {
        instance_id: String,
        progress: PushProgress,
    },
    Pushed {
        instance_id: String,
        result: Result<Box<Committed>, PushError>,
    },
    /// The instance was moved onto the game of the version `version_id`, ready for its pull.
    GameReady {
        instance_id: String,
        version_id: u64,
        job: u64,
        result: Result<Box<Instance>, String>,
    },
    PullProgress {
        instance_id: String,
        progress: PullProgress,
    },
    Pulled {
        instance_id: String,
        result: Result<Box<Pulled>, PullError>,
    },
    Requests {
        instance_id: String,
        result: Result<Vec<ChangeRequest>, Failure>,
    },
    Detail {
        instance_id: String,
        request_id: u64,
        result: Result<Box<RequestDetail>, Failure>,
    },
    /// A comment, a close or a reopen landed, or failed.
    Changed {
        instance_id: String,
        request_id: u64,
        result: Result<(), Failure>,
    },
    Merged {
        instance_id: String,
        request_id: u64,
        result: Result<Box<Merged>, MergeFailure>,
    },
    /// Whether a push of the instance stopped before it ended, read when the tab opens.
    Interrupted {
        instance_id: String,
        stopped: bool,
    },
}

#[cfg(test)]
#[path = "../../../tests/app/cloud/mod.rs"]
mod tests;
