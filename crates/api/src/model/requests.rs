//! Change requests: an editor's (or the owner's) proposed snapshot of a shared instance, its comments, and the owner's merge.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::sync::{Loader, ManifestFile, VersionFile, VersionSummary};

/// Where a request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestStatus {
    Open,
    Closed,
    Merged,
    /// A status this client does not know yet.
    #[serde(other)]
    Unknown,
}

impl RequestStatus {
    /// The value the list route's `status` filter takes.
    pub fn as_str(self) -> &'static str {
        match self {
            RequestStatus::Open => "open",
            RequestStatus::Closed => "closed",
            RequestStatus::Merged => "merged",
            RequestStatus::Unknown => "all",
        }
    }
}

/// The account that wrote a request or a comment.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Author {
    pub username: Option<String>,
}

/// A change request, without its files.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChangeRequest {
    pub id: u64,
    pub title: String,
    pub description: Option<String>,
    pub status: RequestStatus,
    pub author: Author,
    /// The version the proposal was made on, or `None` for an instance that had no version.
    pub base_version_id: Option<u64>,
    pub minecraft_version: Option<String>,
    pub loader: Option<String>,
    pub loader_version: Option<String>,
    pub file_count: u64,
    pub total_bytes: u64,
    pub merged_version_id: Option<u64>,
    /// Current approvals and requests for changes (stale reviews are not counted).
    #[serde(default)]
    pub reviews: ReviewCounts,
    pub created_at: String,
    pub updated_at: String,
    pub closed_at: Option<String>,
    pub merged_at: Option<String>,
}

/// One file in a diff.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DiffEntry {
    pub path: String,
    pub sha256: String,
    pub size: u64,
}

/// What a request changes against one version, each list sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DiffSide {
    pub added: Vec<DiffEntry>,
    pub changed: Vec<DiffEntry>,
    pub removed: Vec<DiffEntry>,
}

impl DiffSide {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// The request against its base, and against the current head when that has moved on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RequestDiff {
    pub base: DiffSide,
    /// `None` while the base is still the latest version.
    pub head: Option<DiffSide>,
}

/// A comment on a request.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Comment {
    pub id: u64,
    pub author: Author,
    pub body: String,
    pub created_at: String,
    pub updated_at: String,
}

/// A request with its files, its diff and its comments.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RequestDetail {
    pub change_request: ChangeRequest,
    /// The proposal's files, each with a presigned GET.
    pub files: Vec<VersionFile>,
    /// True when the head has moved on since the request's base.
    pub stale: bool,
    pub diff: RequestDiff,
    /// Oldest first.
    pub comments: Vec<Comment>,
    /// One standing review per reviewer, by last change.
    #[serde(default)]
    pub reviews: Vec<Review>,
}

/// What a reviewer says of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    /// A state this client does not know yet.
    #[serde(other)]
    Unknown,
}

/// A reviewer's standing review. A new proposal makes it `stale` until its reviewer reviews again.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Review {
    pub author: Author,
    pub state: ReviewState,
    pub body: Option<String>,
    pub stale: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// How many current reviews approve a request or ask for changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct ReviewCounts {
    pub approved: u64,
    pub changes_requested: u64,
}

/// The body that opens a request, or sends an open one a new proposal: the whole file list, the game and the base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BeginRequest {
    /// Required to open a request; optional for an update, which keeps the old one when it is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Sent as `null` for an instance with no version yet.
    pub base_version_id: Option<u64>,
    pub files: Vec<ManifestFile>,
    pub minecraft_version: String,
    pub loader: Loader,
    pub loader_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<u64>,
}

/// Which side a merge keeps for a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Head,
    Request,
}

/// The owner's answers to a merge's conflicts: a side for each conflicting path, and for the game when it conflicts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Resolution {
    pub files: BTreeMap<String, Side>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<Side>,
}

/// What a merge wrote.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Merged {
    pub version: VersionSummary,
    pub change_request: ChangeRequest,
}

/// What a committed upload wrote: a version of the main line, or a change request.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Committed {
    Version { version: VersionSummary },
    Request { change_request: ChangeRequest },
}

#[cfg(test)]
#[path = "../../tests/model/requests.rs"]
mod tests;
