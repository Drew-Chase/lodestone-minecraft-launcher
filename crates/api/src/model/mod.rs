//! The bodies the API takes and answers with, as `website/api/README.md` describes them. Times are ISO 8601 strings in UTC,
//! kept as the API wrote them.

pub mod account;
pub mod auth;
pub mod requests;
pub mod sync;

pub use account::{ActiveSession, Device, Devices, User};
pub use auth::{DeviceCode, DeviceGrant, DeviceInfo, GrantedDevice, Session};
pub use requests::{
    Author, BeginRequest, ChangeRequest, Comment, Committed, DiffEntry, DiffSide, Merged, RequestDetail, RequestDiff, RequestStatus, Resolution,
    Review, ReviewCounts, ReviewState, Side,
};
pub use sync::{
    BeginUpload, BlobUpload, Instance, Loader, ManifestFile, Owner, Role, Storage, UploadSession, UploadUrls, VersionDetail, VersionFile,
    VersionSummary,
};

/// A token shown in a `Debug` print as its length only, so a logged value never carries it.
pub(crate) struct Redacted<'a>(pub &'a str);

impl std::fmt::Debug for Redacted<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "<{} characters>", self.0.chars().count())
    }
}

#[cfg(test)]
#[path = "../../tests/model/mod.rs"]
mod tests;
