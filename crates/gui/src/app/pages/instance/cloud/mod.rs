//! The instance page's Cloud tab: the instance's link to its cloud copy, push and pull, and the change requests on it.
//!
//! The tab holds only what it shows. Every message that reaches the network or the disk is carried out by the root
//! (`app/cloud/actions.rs` and `review.rs`), which fills the tab in through its setters as the answers land.

mod requests;
mod reviews;
mod view;

use std::collections::BTreeMap;

use lodestone_api::model::{ChangeRequest, Instance as CloudInstance, RequestDetail, Resolution, ReviewState, Side};

use crate::app::cloud::link::{CloudLink, LinkRole};

/// Something the tab reads from the API: not asked yet, on its way, there, or failed with the line to show.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Load<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

/// The Lodestone account as the tab needs it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Account {
    pub signed_in: bool,
    pub username: Option<String>,
}

/// A push, pull or game switch under way.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub label: String,
    /// `None` while the size of the work is not known.
    pub fraction: Option<f32>,
}

/// The form that opens a request, or sends an open one a new proposal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proposal {
    /// The request this updates, or `None` for a new one.
    pub update_of: Option<u64>,
    pub title: String,
    pub description: String,
}

/// The owner's choices for a merge that conflicted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conflict {
    pub paths: Vec<String>,
    pub game: bool,
    pub picks: BTreeMap<String, Side>,
    pub game_pick: Option<Side>,
}

impl Conflict {
    pub fn new(paths: Vec<String>, game: bool) -> Self {
        Self {
            paths,
            game,
            ..Self::default()
        }
    }

    /// The resolution to send, once every path (and the game, when it conflicts) has a side.
    pub fn resolution(&self) -> Option<Resolution> {
        let complete = self.paths.iter().all(|path| self.picks.contains_key(path)) && (!self.game || self.game_pick.is_some());
        complete.then(|| Resolution {
            files: self.picks.clone(),
            game: if self.game { self.game_pick } else { None },
        })
    }
}

/// The request the tab shows in full.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub id: u64,
    pub load: Load<Box<RequestDetail>>,
    /// The comment being written.
    pub comment: String,
    pub conflict: Option<Conflict>,
}

/// The Cloud tab's messages. The root carries out every one but the form edits ([`Message::is_local`]).
#[derive(Debug, Clone)]
pub enum Message {
    /// Opens Settings, where the Lodestone sign-in is.
    SignIn,
    /// Makes a new cloud copy of this instance, owned by the account, and links it.
    Create,
    /// Links to the cloud instance with this id.
    Link(u64),
    Unlink,
    Refresh,
    Push,
    Pull,
    /// Stops the push or pull under way.
    Cancel,
    /// Opens the proposal form, for a new request or to update the request with this id.
    Propose(Option<u64>),
    SubmitProposal,
    CancelProposal,
    Title(String),
    Description(String),
    OpenRequest(u64),
    CloseDetail,
    Comment(String),
    PostComment,
    DeleteComment(u64),
    Merge,
    PickSide(String, Side),
    PickGame(Side),
    CloseRequest,
    ReopenRequest,
    /// Approves the request shown or asks for changes, with the comment box as the note.
    Review(ReviewState),
    /// Withdraws the account's review of the request shown.
    WithdrawReview,
}

impl Message {
    /// True for the messages the tab applies itself, with no work for the root.
    pub fn is_local(&self) -> bool {
        matches!(
            self,
            Message::CancelProposal
                | Message::Title(_)
                | Message::Description(_)
                | Message::CloseDetail
                | Message::Comment(_)
                | Message::PickSide(..)
                | Message::PickGame(_)
        )
    }
}

/// The tab's state.
#[derive(Debug, Clone, Default)]
pub struct State {
    account: Account,
    link: Option<CloudLink>,
    remote: Load<Box<CloudInstance>>,
    /// The cloud copies an unlinked instance may link to.
    choices: Load<Vec<CloudInstance>>,
    job: Option<Job>,
    /// The last outcome or failure, shown under the status.
    notice: Option<String>,
    requests: Load<Vec<ChangeRequest>>,
    detail: Option<Detail>,
    proposal: Option<Proposal>,
}

impl State {
    /// Starts the tab over for an instance with `link`, as `account` stands.
    pub fn show(&mut self, account: Account, link: Option<CloudLink>) {
        *self = State {
            account,
            link,
            ..State::default()
        };
    }

    /// Applies a form edit. Other messages are the root's and leave the state alone.
    pub fn apply(&mut self, message: &Message) {
        match message {
            Message::CancelProposal => self.proposal = None,
            Message::Title(title) => {
                if let Some(form) = &mut self.proposal {
                    form.title = title.clone();
                }
            }
            Message::Description(description) => {
                if let Some(form) = &mut self.proposal {
                    form.description = description.clone();
                }
            }
            Message::CloseDetail => self.detail = None,
            Message::Comment(comment) => {
                if let Some(detail) = &mut self.detail {
                    detail.comment = comment.clone();
                }
            }
            Message::PickSide(path, side) => {
                if let Some(conflict) = self.detail.as_mut().and_then(|detail| detail.conflict.as_mut()) {
                    conflict.picks.insert(path.clone(), *side);
                }
            }
            Message::PickGame(side) => {
                if let Some(conflict) = self.detail.as_mut().and_then(|detail| detail.conflict.as_mut()) {
                    conflict.game_pick = Some(*side);
                }
            }
            _ => {}
        }
    }

    #[cfg(test)]
    pub fn link(&self) -> Option<&CloudLink> {
        self.link.as_ref()
    }

    pub fn set_link(&mut self, link: Option<CloudLink>) {
        self.link = link;
    }

    pub fn set_remote(&mut self, remote: Load<Box<CloudInstance>>) {
        self.remote = remote;
    }

    pub fn set_choices(&mut self, choices: Load<Vec<CloudInstance>>) {
        self.choices = choices;
    }

    pub fn set_job(&mut self, job: Option<Job>) {
        self.job = job;
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn set_notice(&mut self, notice: Option<String>) {
        self.notice = notice;
    }

    pub fn set_requests(&mut self, requests: Load<Vec<ChangeRequest>>) {
        self.requests = requests;
    }

    /// Opens the proposal form, filled in from the request it updates.
    pub fn open_proposal(&mut self, update_of: Option<u64>) {
        let (title, description) = match (update_of, self.detail.as_ref().map(|detail| &detail.load)) {
            (Some(_), Some(Load::Ready(detail))) => (
                detail.change_request.title.clone(),
                detail.change_request.description.clone().unwrap_or_default(),
            ),
            _ => (String::new(), String::new()),
        };
        self.proposal = Some(Proposal {
            update_of,
            title,
            description,
        });
    }

    pub fn proposal(&self) -> Option<&Proposal> {
        self.proposal.as_ref()
    }

    pub fn close_proposal(&mut self) {
        self.proposal = None;
    }

    /// Shows the request `id`, loading.
    pub fn open_detail(&mut self, id: u64) {
        self.detail = Some(Detail {
            id,
            load: Load::Loading,
            comment: String::new(),
            conflict: None,
        });
    }

    pub fn detail(&self) -> Option<&Detail> {
        self.detail.as_ref()
    }

    /// Fills in the request `id`, when it is still the one shown.
    pub fn set_detail(&mut self, id: u64, load: Load<Box<RequestDetail>>) {
        if let Some(detail) = self.detail.as_mut().filter(|detail| detail.id == id) {
            detail.load = load;
        }
    }

    pub fn clear_comment(&mut self) {
        if let Some(detail) = &mut self.detail {
            detail.comment.clear();
        }
    }

    pub fn set_conflict(&mut self, id: u64, conflict: Option<Conflict>) {
        if let Some(detail) = self.detail.as_mut().filter(|detail| detail.id == id) {
            detail.conflict = conflict;
        }
    }

    /// The role this computer has on the linked copy.
    pub fn role(&self) -> Option<LinkRole> {
        self.link.as_ref().map(|link| link.role)
    }

    /// True when the signed-in account wrote the request shown.
    pub fn is_author(&self) -> bool {
        match (&self.account.username, self.detail.as_ref().map(|detail| &detail.load)) {
            (Some(name), Some(Load::Ready(detail))) => detail.change_request.author.username.as_deref() == Some(name.as_str()),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/cloud/mod.rs"]
mod tests;
