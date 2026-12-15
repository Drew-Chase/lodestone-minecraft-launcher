//! The push engine: sends an owner's instance to its cloud copy as a new version.
//!
//! A push builds the manifest of the synced folders ([`lodestone_sync::build`], on the blocking pool), begins an upload
//! that names the version it was made on, PUTs each blob the API asks for (four at a time, with the exact signed headers),
//! and commits. Along the way:
//! - Addresses that are nearly out of their 15 minutes, or that storage refuses, are replaced through the session's
//!   fresh-URLs route, which keeps the session's tag, so the blobs already sent still count.
//! - A commit that finds blobs missing PUTs them again, up to [`plan::MAX_ROUNDS`] commits.
//! - A session that runs past its hour is begun again once.
//! - `<instance>/.lodestone/sync-push.json` ([`journal`]) records the session, so a push stopped by a restart carries on
//!   with it when the same push runs again on the same files.
//!
//! Every call asks the [`TokenSource`] for its access token, so a long push never runs on a token that has run out. A
//! [`PushError::SignedOut`] means the session ended; the caller tells the Lodestone account
//! (`lodestone_account::Message::SessionEnded`).

pub mod api;
pub mod journal;
pub mod plan;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lodestone_api::ErrorCode;
use lodestone_api::model::{BeginRequest, BeginUpload, BlobUpload, Committed, Loader, ManifestFile};
use lodestone_sync::{FileEntry, HashCache};
use serde::{Deserialize, Serialize};
use sipper::{Sender as ProgressSender, Sipper, sipper};
use tokio::task::JoinSet;
use tracing::{info, warn};

pub use self::api::{Begin, PutFailure, SyncApi};
use self::journal::Journal;
pub use self::plan::PushError;
use self::plan::{AfterCommit, api_failure};
use crate::app::lodestone_account::TokenSource;

/// PUTs that run at once.
const PARALLEL: usize = 4;

/// How often the upload's progress is reported while PUTs run.
const REPORT_EVERY: Duration = Duration::from_millis(200);

/// What a push is for: the cloud copy, the version it is made on, and what the new version records. The journal keeps
/// it, so an interrupted push can carry on only when it is run again for the same thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// The instance's id on the website.
    pub cloud_id: u64,
    /// The latest version this computer has, or `None` for a cloud copy with no version yet.
    pub base_version_id: Option<u64>,
    /// This computer's device, from the Lodestone sign-in.
    pub device_id: Option<u64>,
    pub minecraft_version: String,
    pub loader: Loader,
    pub loader_version: Option<String>,
    /// The version's message. A request carries its title instead.
    pub message: Option<String>,
    /// What the commit writes. A journal from before requests existed reads as a version.
    #[serde(default)]
    pub kind: Kind,
}

/// What a push writes: a version of the main line (the owner's), or a change request (an editor's proposal).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Version,
    /// Opens a request.
    Request { title: String, description: Option<String> },
    /// Sends the open request `request_id` a new proposal. A title or description left `None` keeps the old one.
    Update {
        request_id: u64,
        title: Option<String>,
        description: Option<String>,
    },
}

/// A push of the instance in `instance_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushRequest {
    pub instance_dir: PathBuf,
    pub target: Target,
}

/// Where a push stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Reading the synced folders; `done` and `total` count files.
    Hashing,
    /// Sending blobs; `done` and `total` count bytes.
    Uploading,
    Committing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushProgress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

/// What an interrupted push of `instance_dir` was for, if one was stopped before it ended. It reads a file, so it runs on
/// the blocking pool.
pub fn interrupted(instance_dir: &Path) -> Option<Target> {
    journal::load(instance_dir).map(|journal| journal.target)
}

/// Pushes `request` through the Lodestone API, as the account `tokens` holds. Setting `cancel` stops it; the journal is
/// kept, so running the same push again carries on.
pub fn push(request: PushRequest, tokens: TokenSource, cancel: Arc<AtomicBool>) -> impl Sipper<Result<Committed, PushError>, PushProgress> {
    push_with(Arc::new(api::Live::new()), request, tokens, cancel)
}

/// [`push`] through `api`.
pub fn push_with(
    api: Arc<dyn SyncApi>,
    request: PushRequest,
    tokens: TokenSource,
    cancel: Arc<AtomicBool>,
) -> impl Sipper<Result<Committed, PushError>, PushProgress> {
    sipper(move |mut progress: ProgressSender<PushProgress>| async move {
        let engine = Engine {
            api,
            tokens,
            request,
            cancel,
        };
        let result = engine.run(&mut progress).await;
        match &result {
            Ok(Committed::Version { version }) => info!("Pushed version {} of cloud instance {}", version.id, engine.request.target.cloud_id),
            Ok(Committed::Request { change_request }) => {
                info!(
                    "Sent change request {} of cloud instance {}",
                    change_request.id, engine.request.target.cloud_id
                )
            }
            Err(error) => warn!("The push to cloud instance {} ended: {error:?}", engine.request.target.cloud_id),
        }
        let finished = match &result {
            Ok(_) => true,
            Err(error) => !plan::keeps_journal(error),
        };
        if finished {
            let dir = engine.request.instance_dir.clone();
            let _ = tokio::task::spawn_blocking(move || journal::remove(&dir)).await;
        }
        result
    })
}

/// An upload session and the PUTs it still needs.
struct Upload {
    id: String,
    pending: Vec<BlobUpload>,
    /// When the pending addresses were issued.
    issued: Instant,
}

struct Engine {
    api: Arc<dyn SyncApi>,
    tokens: TokenSource,
    request: PushRequest,
    cancel: Arc<AtomicBool>,
}

impl Engine {
    async fn run(&self, progress: &mut ProgressSender<PushProgress>) -> Result<Committed, PushError> {
        let files = self.manifest(progress).await?;
        let digest = plan::digest(&files);
        let sources = sources(&self.request.instance_dir, &files);

        let dir = self.request.instance_dir.clone();
        let kept = tokio::task::spawn_blocking(move || journal::load(&dir)).await.ok().flatten();
        let resumable = plan::resume_from(kept.as_ref(), &self.request.target, &digest, now_unix());
        let mut upload = match resumable {
            Some(id) => match self.fresh(&id).await {
                Ok(upload) => {
                    info!("Carrying on with upload {id}");
                    upload
                }
                Err(Resume::Gone) => self.begin(&files, &digest).await?,
                Err(Resume::Failed(error)) => return Err(error),
            },
            None => self.begin(&files, &digest).await?,
        };

        let mut begun_again = false;
        let mut round = 1;
        loop {
            self.put_all(&mut upload, &sources, progress).await?;
            self.check()?;
            progress
                .send(PushProgress {
                    stage: Stage::Committing,
                    done: 0,
                    total: 0,
                })
                .await;
            let token = self.tokens.access_token().await?;
            let error = match self.api.commit(token, self.request.target.cloud_id, upload.id.clone()).await {
                Ok(committed) => return Ok(committed),
                Err(error) => error,
            };
            match plan::after_commit(&error, round, begun_again) {
                AfterCommit::PutAgain(missing) => {
                    info!("The commit found {} blobs missing; sending them again", missing.len());
                    round += 1;
                    upload = self.fresh(&upload.id).await.map_err(Resume::into_error)?;
                }
                AfterCommit::BeginAgain => {
                    info!("Upload {} ran out of time; beginning again", upload.id);
                    begun_again = true;
                    round = 1;
                    upload = self.begin(&files, &digest).await?;
                }
                AfterCommit::Stop(error) => return Err(error),
            }
        }
    }

    fn check(&self) -> Result<(), PushError> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(PushError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// The synced files, hashed on the blocking pool with the instance's hash cache.
    async fn manifest(&self, progress: &mut ProgressSender<PushProgress>) -> Result<Vec<FileEntry>, PushError> {
        let dir = self.request.instance_dir.clone();
        let cancel = self.cancel.clone();
        let (reports, mut received) = tokio::sync::mpsc::unbounded_channel();
        let mut handle = tokio::task::spawn_blocking(move || {
            let mut cache = HashCache::load(&dir);
            let built = lodestone_sync::build(&dir, &mut cache, &cancel, |report| {
                let _ = reports.send(report);
            });
            if built.is_ok()
                && let Err(error) = cache.save(&dir)
            {
                warn!("The sync hash cache could not be saved: {error}");
            }
            built
        });
        let built = loop {
            tokio::select! {
                Some(report) = received.recv() => {
                    progress.send(PushProgress {
                        stage: Stage::Hashing,
                        done: report.files_done as u64,
                        total: report.files_total as u64,
                    }).await;
                }
                joined = &mut handle => break joined,
            }
        };
        let built = built.map_err(|error| PushError::Io(error.to_string()))?.map_err(|error| match error {
            lodestone_sync::Error::Cancelled => PushError::Cancelled,
            lodestone_sync::Error::TooManyFiles => PushError::TooManyFiles,
            other => PushError::Io(other.to_string()),
        })?;
        if !built.problems.is_empty() {
            return Err(PushError::Problems(built.problems));
        }
        if built.files.is_empty() {
            return Err(PushError::Empty);
        }
        Ok(built.files)
    }

    /// Begins an upload of `files` and records it in the journal.
    async fn begin(&self, files: &[FileEntry], digest: &str) -> Result<Upload, PushError> {
        self.check()?;
        let target = &self.request.target;
        let body = begin_body(target, files.iter().map(manifest_file).collect());
        let token = self.tokens.access_token().await?;
        let session = self.api.begin(token, target.cloud_id, body).await.map_err(|error| api_failure(&error))?;
        info!(
            "Began upload {} ({} to send, {} already held)",
            session.upload_id,
            session.uploads.len(),
            session.reused
        );

        let expires = journal::unix_time(&session.expires_at).unwrap_or_else(|| now_unix() + 3600);
        let record = Journal::new(session.upload_id.clone(), expires, digest.to_owned(), target.clone());
        let dir = self.request.instance_dir.clone();
        match tokio::task::spawn_blocking(move || journal::save(&dir, &record)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!("The push journal could not be written: {error}"),
            Err(error) => warn!("The push journal could not be written: {error}"),
        }
        Ok(Upload {
            id: session.upload_id,
            pending: session.uploads,
            issued: Instant::now(),
        })
    }

    /// The session's remaining blobs with fresh addresses.
    async fn fresh(&self, upload_id: &str) -> Result<Upload, Resume> {
        let token = self.tokens.access_token().await.map_err(|error| Resume::Failed(error.into()))?;
        match self.api.fresh_urls(token, self.request.target.cloud_id, upload_id.to_owned()).await {
            Ok(urls) => Ok(Upload {
                id: upload_id.to_owned(),
                pending: urls.uploads,
                issued: Instant::now(),
            }),
            Err(error) => match error.code() {
                Some(ErrorCode::UploadExpired | ErrorCode::UploadCommitted | ErrorCode::NotFound) => Err(Resume::Gone),
                _ => Err(Resume::Failed(api_failure(&error))),
            },
        }
    }

    /// PUTs every pending blob, [`PARALLEL`] at a time. Addresses near the end of their life, or refused by storage, are
    /// replaced once the PUTs in flight have finished, since the fresh list names every blob not yet stored.
    async fn put_all(
        &self,
        upload: &mut Upload,
        sources: &HashMap<String, PathBuf>,
        progress: &mut ProgressSender<PushProgress>,
    ) -> Result<(), PushError> {
        let total: u64 = upload.pending.iter().map(|blob| blob.size).sum();
        let sent = Arc::new(AtomicU64::new(0));
        let mut queue: VecDeque<BlobUpload> = std::mem::take(&mut upload.pending).into();
        let mut running = JoinSet::new();
        let mut refused = false;
        let mut refreshed_after_refusal = false;
        progress
            .send(PushProgress {
                stage: Stage::Uploading,
                done: 0,
                total,
            })
            .await;

        loop {
            self.check()?;
            let stale = refused || plan::urls_stale(upload.issued, Instant::now());
            if stale && running.is_empty() {
                if refused {
                    if refreshed_after_refusal {
                        return Err(PushError::Refused("storage refused the upload".to_owned()));
                    }
                    refreshed_after_refusal = true;
                }
                refused = false;
                let fresh = self.fresh(&upload.id).await.map_err(Resume::into_error)?;
                queue = fresh.pending.into();
                upload.issued = fresh.issued;
            }
            if !stale {
                while running.len() < PARALLEL
                    && let Some(blob) = queue.pop_front()
                {
                    let file = sources
                        .get(&blob.sha256)
                        .cloned()
                        .ok_or_else(|| PushError::Refused(format!("the API asked for an unknown blob {}", blob.sha256)))?;
                    let api = self.api.clone();
                    let sent = sent.clone();
                    running.spawn(async move { api.put(blob, file, sent).await });
                }
            }
            if running.is_empty() && queue.is_empty() {
                break;
            }
            tokio::select! {
                joined = running.join_next(), if !running.is_empty() => match joined {
                    Some(Ok(Ok(()))) | None => {}
                    Some(Ok(Err(PutFailure::Refused))) => refused = true,
                    Some(Ok(Err(PutFailure::Failed(error)))) => {
                        warn!("A blob could not be sent: {error}");
                        return Err(PushError::Unreachable);
                    }
                    Some(Err(error)) => return Err(PushError::Io(error.to_string())),
                },
                () = tokio::time::sleep(REPORT_EVERY) => {}
            }
            progress
                .send(PushProgress {
                    stage: Stage::Uploading,
                    done: sent.load(Ordering::Relaxed).min(total),
                    total,
                })
                .await;
        }
        Ok(())
    }
}

/// Why a session could not be carried on.
enum Resume {
    /// The session is over (expired, committed or unknown): begin a new one.
    Gone,
    Failed(PushError),
}

impl Resume {
    fn into_error(self) -> PushError {
        match self {
            Resume::Gone => PushError::TooSlow,
            Resume::Failed(error) => error,
        }
    }
}

/// The file on disk for each blob: the first path with that digest.
fn sources(instance_dir: &Path, files: &[FileEntry]) -> HashMap<String, PathBuf> {
    let mut sources = HashMap::with_capacity(files.len());
    for file in files {
        sources.entry(file.sha256.clone()).or_insert_with(|| instance_dir.join(&file.path));
    }
    sources
}

/// The body that begins `target`'s upload of `files`.
pub fn begin_body(target: &Target, files: Vec<ManifestFile>) -> Begin {
    let request = |title: Option<String>, description: Option<String>, files: Vec<ManifestFile>| BeginRequest {
        title,
        description,
        base_version_id: target.base_version_id,
        files,
        minecraft_version: target.minecraft_version.clone(),
        loader: target.loader,
        loader_version: target.loader_version.clone(),
        device_id: target.device_id,
    };
    match &target.kind {
        Kind::Version => Begin::Version(BeginUpload {
            files,
            base_version_id: target.base_version_id,
            device_id: target.device_id,
            minecraft_version: target.minecraft_version.clone(),
            loader: target.loader,
            loader_version: target.loader_version.clone(),
            message: target.message.clone(),
        }),
        Kind::Request { title, description } => Begin::Request(request(Some(title.clone()), description.clone(), files)),
        Kind::Update {
            request_id,
            title,
            description,
        } => Begin::Update(*request_id, request(title.clone(), description.clone(), files)),
    }
}

/// A manifest entry in the API's form.
pub fn manifest_file(file: &FileEntry) -> ManifestFile {
    ManifestFile {
        path: file.path.clone(),
        sha256: file.sha256.clone(),
        size: file.size,
        mtime_ms: file.mtime_ms,
    }
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
#[path = "../../../../tests/app/cloud/push/mod.rs"]
mod tests;
