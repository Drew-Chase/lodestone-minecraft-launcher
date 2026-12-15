//! The pull engine: brings a mirror to a version of its cloud copy.
//!
//! A pull reads the version's file list, hashes the instance's synced folders ([`lodestone_sync::build`], on the blocking pool),
//! and works out what differs by SHA-256 per path ([`plan::plan`]). It downloads each missing digest once into
//! `<instance>/.lodestone/sync-staging/`, checking its SHA-256 as it lands, and only when every file is there does it move them
//! into place and remove the files the version dropped. A removal is limited to files an earlier pull placed and that are still as
//! it placed them (`<instance>/.lodestone/sync-placed.json`, [`plan::Placed`]), so the player's own files stay.
//!
//! The caller makes sure the instance's game is not running, and that the instance is on the version's game first (roadmap 3.10).
//! Setting the cancel flag stops the pull before anything is moved into place.

pub mod plan;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use lodestone_api::model::{VersionDetail, VersionFile, VersionSummary};
use lodestone_api::{Client, Error, ErrorCode};
use lodestone_sync::HashCache;
use sipper::{Sender as ProgressSender, Sipper, sipper};
use tokio::task::JoinSet;
use tracing::{info, warn};

use self::plan::{Placed, Plan, Refusal};
use crate::app::lodestone_account::TokenSource;
use crate::app::lodestone_account::tokens::{BoxFuture, TokenError};

/// Downloads that run at once.
const PARALLEL: usize = 4;
/// Presigned GETs last 900 seconds; the list is read again when this much of that has passed.
const URLS_FRESH_FOR: Duration = Duration::from_secs(780);
/// How often the download's progress is reported.
const REPORT_EVERY: Duration = Duration::from_millis(200);

/// What the pull needs from outside. [`Live`] is the real one; the tests use a stand-in.
pub trait PullApi: Send + Sync + 'static {
    /// The version `version_id` with its files, or the latest when `None`.
    fn version(&self, token: String, cloud_id: u64, version_id: Option<u64>) -> BoxFuture<Result<VersionDetail, Error>>;
    /// Downloads `file` to `path`, checking its SHA-256 and size, and adds the bytes received to `received`.
    fn fetch(&self, file: VersionFile, path: PathBuf, received: Arc<AtomicU64>) -> BoxFuture<Result<(), String>>;
}

/// The Lodestone API and the shared HTTP client for storage.
pub struct Live {
    client: Client,
    http: reqwest::Client,
}

impl Live {
    pub fn new() -> Self {
        Self {
            client: Client::new(lodestone_api::default_base_url(), crate::app::lodestone_account::user_agent()),
            http: lodestone_net::client(),
        }
    }
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl PullApi for Live {
    fn version(&self, token: String, cloud_id: u64, version_id: Option<u64>) -> BoxFuture<Result<VersionDetail, Error>> {
        let client = self.client.clone();
        Box::pin(async move {
            match version_id {
                Some(id) => client.version(&token, cloud_id, id).await,
                None => client.latest_version(&token, cloud_id).await,
            }
        })
    }

    fn fetch(&self, file: VersionFile, path: PathBuf, received: Arc<AtomicU64>) -> BoxFuture<Result<(), String>> {
        let http = self.http.clone();
        Box::pin(async move {
            let target = lodestone_net::download::Target {
                size: Some(file.size),
                ..lodestone_net::download::Target::unchecked(file.url, path).with_sha256(file.sha256)
            };
            let mut reported = 0;
            lodestone_net::download::fetch(&http, &target, |done, _| {
                received.fetch_add(done.saturating_sub(reported), Ordering::Relaxed);
                reported = done;
            })
            .await
            .map(drop)
            .map_err(|error| error.to_string())
        })
    }
}

/// A pull of the cloud instance `cloud_id` into `instance_dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub instance_dir: PathBuf,
    pub cloud_id: u64,
    /// The version to pull, or the latest when `None`.
    pub version_id: Option<u64>,
}

/// Where a pull stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Reading the version and the instance's files; `done` and `total` count files.
    Reading,
    /// Downloading; `done` and `total` count bytes.
    Downloading,
    /// Moving the files into place.
    Applying,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PullProgress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

/// What a pull did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pulled {
    pub version: VersionSummary,
    pub written: usize,
    pub removed: usize,
}

/// Why a pull stopped. The instance is left as it was unless the pull reached its last step ([`PullError::Apply`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullError {
    /// The cloud copy has no version yet.
    Empty,
    SignedOut,
    Unreachable,
    /// The version names a path a mirror will not write.
    Unsafe(String),
    /// A download failed or did not match its digest.
    Download(String),
    Cancelled,
    /// Reading the instance or the staging folder failed.
    Io(String),
    /// Moving files into place failed part way; some files are the new version's and some the old.
    Apply(String),
    /// Another answer from the API.
    Api(ErrorCode),
}

impl From<TokenError> for PullError {
    fn from(error: TokenError) -> Self {
        match error {
            TokenError::SignedOut => PullError::SignedOut,
            TokenError::Unreachable => PullError::Unreachable,
            TokenError::Other(_) => PullError::Unreachable,
        }
    }
}

fn api_failure(error: &Error) -> PullError {
    match error {
        Error::Network(_) => PullError::Unreachable,
        Error::Body(error) => PullError::Download(error.to_string()),
        Error::Api { .. } if error.needs_sign_in() => PullError::SignedOut,
        Error::Api {
            code: ErrorCode::NotFound, ..
        } => PullError::Empty,
        Error::Api { code, .. } => PullError::Api(code.clone()),
    }
}

/// Pulls `request` through the Lodestone API, as the account `tokens` holds.
pub fn pull(request: PullRequest, tokens: TokenSource, cancel: Arc<AtomicBool>) -> impl Sipper<Result<Pulled, PullError>, PullProgress> {
    pull_with(Arc::new(Live::new()), request, tokens, cancel)
}

/// [`pull`] through `api`.
pub fn pull_with(
    api: Arc<dyn PullApi>,
    request: PullRequest,
    tokens: TokenSource,
    cancel: Arc<AtomicBool>,
) -> impl Sipper<Result<Pulled, PullError>, PullProgress> {
    sipper(move |mut progress: ProgressSender<PullProgress>| async move {
        let engine = Engine {
            api,
            tokens,
            request,
            cancel,
        };
        let result = engine.run(&mut progress).await;
        match &result {
            Ok(pulled) => info!(
                "Pulled version {} of cloud instance {} ({} written, {} removed)",
                pulled.version.id, engine.request.cloud_id, pulled.written, pulled.removed
            ),
            Err(error) => warn!("The pull of cloud instance {} ended: {error:?}", engine.request.cloud_id),
        }
        let staging = staging_dir(&engine.request.instance_dir);
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(staging)).await;
        result
    })
}

struct Engine {
    api: Arc<dyn PullApi>,
    tokens: TokenSource,
    request: PullRequest,
    cancel: Arc<AtomicBool>,
}

impl Engine {
    async fn run(&self, progress: &mut ProgressSender<PullProgress>) -> Result<Pulled, PullError> {
        let mut detail = self.detail(self.request.version_id).await?;
        let mut issued = Instant::now();
        let version_id = detail.version.id;

        let (local, placed) = self.local(progress).await?;
        let plan = plan::plan(&detail.files, &local, &placed).map_err(|Refusal::Unsafe(path)| PullError::Unsafe(path))?;
        info!(
            "Pull of version {version_id}: {} to fetch, {} to remove, {} unchanged",
            plan.fetch.len(),
            plan.remove.len(),
            plan.unchanged
        );

        let staging = staging_dir(&self.request.instance_dir);
        std::fs::create_dir_all(&staging).map_err(|error| PullError::Io(error.to_string()))?;
        let total = plan.bytes();
        let received = Arc::new(AtomicU64::new(0));
        let mut queue: Vec<VersionFile> = unique_digests(&plan);
        let mut running = JoinSet::new();
        progress
            .send(PullProgress {
                stage: Stage::Downloading,
                done: 0,
                total,
            })
            .await;
        loop {
            self.check()?;
            if issued.elapsed() > URLS_FRESH_FOR && running.is_empty() && !queue.is_empty() {
                detail = self.detail(Some(version_id)).await?;
                issued = Instant::now();
                let fresh: HashMap<&str, &str> = detail.files.iter().map(|file| (file.sha256.as_str(), file.url.as_str())).collect();
                for file in &mut queue {
                    if let Some(url) = fresh.get(file.sha256.as_str()) {
                        file.url = (*url).to_owned();
                    }
                }
            }
            while running.len() < PARALLEL
                && issued.elapsed() <= URLS_FRESH_FOR
                && let Some(file) = queue.pop()
            {
                let path = staging.join(&file.sha256);
                let api = self.api.clone();
                let received = received.clone();
                running.spawn(async move { api.fetch(file, path, received).await });
            }
            if running.is_empty() && queue.is_empty() {
                break;
            }
            tokio::select! {
                joined = running.join_next(), if !running.is_empty() => match joined {
                    Some(Ok(Ok(()))) | None => {}
                    Some(Ok(Err(error))) => return Err(PullError::Download(error)),
                    Some(Err(error)) => return Err(PullError::Io(error.to_string())),
                },
                () = tokio::time::sleep(REPORT_EVERY) => {}
            }
            progress
                .send(PullProgress {
                    stage: Stage::Downloading,
                    done: received.load(Ordering::Relaxed).min(total),
                    total,
                })
                .await;
        }
        self.check()?;

        progress
            .send(PullProgress {
                stage: Stage::Applying,
                done: 0,
                total: (plan.fetch.len() + plan.remove.len()) as u64,
            })
            .await;
        let dir = self.request.instance_dir.clone();
        let record = Placed::of(version_id, &detail.files);
        let (written, removed) = (plan.fetch.len(), plan.remove.len());
        tokio::task::spawn_blocking(move || apply(&dir, &plan, &record))
            .await
            .map_err(|error| PullError::Apply(error.to_string()))?
            .map_err(PullError::Apply)?;
        Ok(Pulled {
            version: detail.version,
            written,
            removed,
        })
    }

    fn check(&self) -> Result<(), PullError> {
        if self.cancel.load(Ordering::SeqCst) {
            Err(PullError::Cancelled)
        } else {
            Ok(())
        }
    }

    async fn detail(&self, version_id: Option<u64>) -> Result<VersionDetail, PullError> {
        let token = self.tokens.access_token().await?;
        self.api
            .version(token, self.request.cloud_id, version_id)
            .await
            .map_err(|error| api_failure(&error))
    }

    /// The instance's synced files and the record of the last pull, read on the blocking pool.
    async fn local(&self, progress: &mut ProgressSender<PullProgress>) -> Result<(Vec<lodestone_sync::FileEntry>, Placed), PullError> {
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
            (built, load_placed(&dir))
        });
        let (built, placed) = loop {
            tokio::select! {
                Some(report) = received.recv() => {
                    progress.send(PullProgress {
                        stage: Stage::Reading,
                        done: report.files_done as u64,
                        total: report.files_total as u64,
                    }).await;
                }
                joined = &mut handle => break joined.map_err(|error| PullError::Io(error.to_string()))?,
            }
        };
        let built = built.map_err(|error| match error {
            lodestone_sync::Error::Cancelled => PullError::Cancelled,
            other => PullError::Io(other.to_string()),
        })?;
        // A path this computer cannot push is still read: the pull only compares digests.
        Ok((built.files, placed))
    }
}

/// One file per digest to download, since a digest that sits at several paths is fetched once and copied.
fn unique_digests(plan: &Plan) -> Vec<VersionFile> {
    let mut seen = std::collections::BTreeSet::new();
    plan.fetch.iter().filter(|file| seen.insert(file.sha256.clone())).cloned().collect()
}

/// `<instance>/.lodestone/sync-staging`, where downloads wait until every one has landed.
pub fn staging_dir(instance_dir: &Path) -> PathBuf {
    instance_dir.join(".lodestone").join("sync-staging")
}

/// `<instance>/.lodestone/sync-placed.json`.
pub fn placed_path(instance_dir: &Path) -> PathBuf {
    instance_dir.join(".lodestone").join("sync-placed.json")
}

/// The record of the last pull, or an empty one when there is none or it cannot be read.
pub fn load_placed(instance_dir: &Path) -> Placed {
    std::fs::read(placed_path(instance_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Moves the staged downloads into place, removes the dropped files, and writes the record.
fn apply(instance_dir: &Path, plan: &Plan, record: &Placed) -> Result<(), String> {
    let staging = staging_dir(instance_dir);
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for file in &plan.fetch {
        *uses.entry(file.sha256.as_str()).or_default() += 1;
    }
    for file in &plan.fetch {
        let source = staging.join(&file.sha256);
        let target = instance_dir.join(&file.path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        let left = uses.get_mut(file.sha256.as_str()).expect("every fetched digest is counted");
        *left -= 1;
        let moved = if *left == 0 {
            std::fs::rename(&source, &target)
        } else {
            std::fs::copy(&source, &target).map(drop)
        };
        moved.map_err(|error| format!("{}: {error}", target.display()))?;
    }
    for path in &plan.remove {
        let target = instance_dir.join(path);
        match std::fs::remove_file(&target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", target.display())),
        }
    }
    let bytes = serde_json::to_vec_pretty(record).map_err(|error| error.to_string())?;
    let path = placed_path(instance_dir);
    let partial = path.with_extension("json.partial");
    std::fs::write(&partial, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&partial, &path).map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "../../../../tests/app/cloud/pull/mod.rs"]
mod tests;
