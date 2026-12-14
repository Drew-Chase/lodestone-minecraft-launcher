//! The push's decisions, apart from the network: what an API failure means for the person, what to do after a commit
//! fails, when the PUT addresses are too old to use, and whether an interrupted push can carry on.

use std::time::{Duration, Instant};

use lodestone_api::{Error, ErrorCode};
use lodestone_sync::{FileEntry, Problem};

use super::Target;
use super::journal::Journal;
use crate::app::lodestone_account::TokenError;

/// How long a presigned PUT address lasts, as the API gives it.
pub const URL_LIFETIME: Duration = Duration::from_secs(900);

/// Addresses with less than this left are replaced before a PUT starts, so a large file does not run past its address.
pub const URL_MARGIN: Duration = Duration::from_secs(120);

/// Commits that may still find blobs missing before the push gives up.
pub const MAX_ROUNDS: u32 = 3;

/// A resumable session with less than this left is begun again instead, since the rest of the push may not fit.
pub const RESUME_MARGIN_SECS: i64 = 120;

/// Why a push ended without a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushError {
    /// Some files have paths that cannot be written on every system. Nothing is pushed until they are renamed, since a
    /// version without them would remove them from every mirror.
    Problems(Vec<Problem>),
    /// None of the synced folders holds a file.
    Empty,
    /// More files than a version may hold.
    TooManyFiles,
    /// The cloud copy has a version this computer has not pulled. Pull first, then push.
    VersionConflict,
    /// The plan's storage is full.
    QuotaExceeded,
    /// The account's plan has no storage.
    PlanRequired,
    /// Too many pushes began this hour. `retry_after` is how long the API asked to wait.
    RateLimited {
        retry_after: Option<Duration>,
    },
    /// The Lodestone session ended; the account must sign in again.
    SignedOut,
    /// Only the owner pushes to the main line.
    NotOwner,
    /// Lodestone or its storage could not be reached.
    Unreachable,
    /// The commit still found blobs missing after every round.
    Incomplete(Vec<String>),
    /// The upload ran past its session's hour twice.
    TooSlow,
    Cancelled,
    /// A file could not be read.
    Io(String),
    /// The API refused for another reason, with its code.
    Refused(String),
}

impl From<TokenError> for PushError {
    fn from(error: TokenError) -> Self {
        match error {
            TokenError::SignedOut => PushError::SignedOut,
            TokenError::Unreachable => PushError::Unreachable,
            TokenError::Other(error) => PushError::Refused(error),
        }
    }
}

/// What an API failure means for the push.
pub fn api_failure(error: &Error) -> PushError {
    match error {
        Error::Network(_) => PushError::Unreachable,
        Error::Body(error) => PushError::Refused(error.to_string()),
        Error::Api { .. } => match error.code() {
            Some(ErrorCode::VersionConflict) => PushError::VersionConflict,
            Some(ErrorCode::QuotaExceeded) => PushError::QuotaExceeded,
            Some(ErrorCode::PlanRequired) => PushError::PlanRequired,
            Some(ErrorCode::RateLimited) => PushError::RateLimited {
                retry_after: error.retry_after(),
            },
            Some(ErrorCode::Forbidden) => PushError::NotOwner,
            Some(ErrorCode::StorageUnavailable) => PushError::Unreachable,
            _ if error.needs_sign_in() => PushError::SignedOut,
            Some(code) => PushError::Refused(code.to_string()),
            None => PushError::Refused(error.to_string()),
        },
    }
}

/// What the push does after a commit failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterCommit {
    /// Some blobs are not stored yet: ask for fresh addresses and PUT them again.
    PutAgain(Vec<String>),
    /// The session ran out: begin a new one.
    BeginAgain,
    Stop(PushError),
}

/// The step after a commit in `round` (from 1) failed with `error`. `begun_again` is true once the push has already
/// begun a second session.
pub fn after_commit(error: &Error, round: u32, begun_again: bool) -> AfterCommit {
    match error.code() {
        Some(ErrorCode::UploadIncomplete) => {
            let missing = match error {
                Error::Api { missing, .. } => missing.clone(),
                _ => Vec::new(),
            };
            if round >= MAX_ROUNDS {
                AfterCommit::Stop(PushError::Incomplete(missing))
            } else {
                AfterCommit::PutAgain(missing)
            }
        }
        Some(ErrorCode::UploadExpired) if !begun_again => AfterCommit::BeginAgain,
        Some(ErrorCode::UploadExpired) => AfterCommit::Stop(PushError::TooSlow),
        _ => AfterCommit::Stop(api_failure(error)),
    }
}

/// Whether a push that ended with `error` keeps its journal, so running it again carries on with the same session.
/// Errors that may pass (a cancel, the network, a rate limit, a sign-in, a file that could not be read) keep it; the rest
/// end the session for good.
pub fn keeps_journal(error: &PushError) -> bool {
    matches!(
        error,
        PushError::Cancelled
            | PushError::Unreachable
            | PushError::RateLimited { .. }
            | PushError::SignedOut
            | PushError::Io(_)
            | PushError::QuotaExceeded
            | PushError::PlanRequired
    )
}

/// True when addresses issued at `issued` should be replaced before a PUT starts at `now`.
pub fn urls_stale(issued: Instant, now: Instant) -> bool {
    now.saturating_duration_since(issued) + URL_MARGIN >= URL_LIFETIME
}

/// A fingerprint of the manifest, so a resumed push can tell whether the files changed while it was stopped. It is
/// FNV-1a over every path, digest and size: change detection, not security.
pub fn digest(files: &[FileEntry]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for file in files {
        for part in [
            file.path.as_bytes(),
            b"\0",
            file.sha256.as_bytes(),
            b"\0",
            &file.size.to_le_bytes(),
            b"\n",
        ] {
            for byte in part {
                hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    format!("{hash:016x}")
}

/// The upload an interrupted push can carry on with: its journal's, when the push is for the same target, the files are
/// the same, and the session has time left at `now_unix`. Otherwise `None`, and the push begins a new session.
pub fn resume_from(journal: Option<&Journal>, target: &Target, digest: &str, now_unix: i64) -> Option<String> {
    let journal = journal?;
    let same = journal.target == *target && journal.digest == digest;
    (same && journal.expires_at_unix - now_unix > RESUME_MARGIN_SECS).then(|| journal.upload_id.clone())
}

#[cfg(test)]
#[path = "../../../../tests/app/cloud/push/plan.rs"]
mod tests;
