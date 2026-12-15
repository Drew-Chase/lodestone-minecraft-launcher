//! Storage, synced instances, uploads and version history.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

/// How much the account stores, and what its plan allows. Sizes are bytes, counted in decimal.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Storage {
    pub used_bytes: u64,
    /// `0` when the plan includes no storage.
    pub limit_bytes: u64,
    /// The plan's key, such as `free`.
    pub plan: String,
    /// The plan's name as shown, such as `Free`.
    pub name: String,
}

/// What the caller may do with an instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Every right, including sharing and deleting.
    Owner,
    /// May upload and commit.
    Editor,
    /// May read.
    Viewer,
    /// A role this client does not know yet.
    #[serde(other)]
    Unknown,
}

/// The account that owns an instance.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Owner {
    pub username: Option<String>,
}

/// A synced instance: one the caller owns, or one shared with the caller.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Instance {
    pub id: u64,
    pub name: String,
    pub role: Role,
    pub owner: Owner,
    /// `None` until the first commit.
    pub latest_version: Option<VersionSummary>,
    pub created_at: String,
    /// True while the owner has no plan with storage or is deleting their account: no new versions or requests.
    #[serde(default)]
    pub frozen: bool,
    /// When a frozen instance is deleted from the cloud, if nothing changes.
    #[serde(default)]
    pub deletes_at: Option<String>,
}

/// One version of an instance, without its files.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionSummary {
    pub id: u64,
    pub created_at: String,
    pub file_count: u64,
    pub total_bytes: u64,
    /// The username of the account that pushed or merged it, when it has one.
    pub pushed_by: Option<String>,
    /// The game the version runs. Versions written before these fields existed name none.
    #[serde(default)]
    pub minecraft_version: Option<String>,
    /// `vanilla`, `fabric`, `quilt`, `forge` or `neoforge`, kept as written.
    #[serde(default)]
    pub loader: Option<String>,
    #[serde(default)]
    pub loader_version: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    /// The version this one was made from.
    #[serde(default)]
    pub parent_version_id: Option<u64>,
    /// The change request this version merged, when it came from one.
    #[serde(default)]
    pub source_request_id: Option<u64>,
}

/// One file of a version, with a presigned address to download it from for 900 seconds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionFile {
    /// The path inside the instance, with `/` between folders.
    pub path: String,
    /// 64 lowercase hex characters.
    pub sha256: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub url: String,
}

/// A version and every file in it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct VersionDetail {
    pub version: VersionSummary,
    pub files: Vec<VersionFile>,
}

/// One file of an upload's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// The path inside the instance: 1 to 512 bytes, `/` between folders, no leading slash, backslash, drive letter, or
    /// empty, `.` or `..` segment.
    pub path: String,
    /// 64 lowercase hex characters.
    pub sha256: String,
    pub size: u64,
    pub mtime_ms: i64,
}

/// The mod loader a version runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

/// The body that begins an upload: the version's whole file list and the game it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BeginUpload {
    /// 1 to 50,000 files.
    pub files: Vec<ManifestFile>,
    /// The latest version this push is made on: the one the client last pulled or pushed, or `None` (sent as `null`) for
    /// an instance with no version. Any other head is refused with `version_conflict`.
    pub base_version_id: Option<u64>,
    /// The device that pushes, when it is one of the caller's active devices.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<u64>,
    pub minecraft_version: String,
    pub loader: Loader,
    /// `None` for vanilla, and sent as `null`.
    pub loader_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A begun upload: the blobs to PUT before the commit.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UploadSession {
    /// 32 hex characters, which the commit takes.
    pub upload_id: String,
    /// The session ends an hour after it began.
    pub expires_at: String,
    /// How many blobs the owner already holds, which need no upload.
    pub reused: u64,
    pub uploads: Vec<BlobUpload>,
}

/// Fresh PUTs for an open upload: the blobs it has not yet stored, and when the session ends.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UploadUrls {
    pub expires_at: String,
    pub uploads: Vec<BlobUpload>,
}

/// One blob to PUT, with the presigned address (valid for 900 seconds) and the headers it was signed with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BlobUpload {
    pub sha256: String,
    pub size: u64,
    pub url: String,
    /// Every header the PUT must send, or the signature fails.
    #[serde(deserialize_with = "headers")]
    pub headers: BTreeMap<String, String>,
}

impl BlobUpload {
    /// The headers as the pairs `lodestone_net::upload::put_file` takes.
    pub fn header_pairs(&self) -> Vec<(String, String)> {
        self.headers.iter().map(|(name, value)| (name.clone(), value.clone())).collect()
    }
}

/// The headers object. PHP writes an empty one as `[]`, so an empty list reads as no headers.
fn headers<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Headers {
        Map(BTreeMap<String, String>),
        Empty([(); 0]),
    }
    Ok(match Headers::deserialize(deserializer)? {
        Headers::Map(map) => map,
        Headers::Empty(_) => BTreeMap::new(),
    })
}

#[cfg(test)]
#[path = "../../tests/model/sync.rs"]
mod tests;
