use std::collections::HashSet;
use std::sync::Mutex;

use lodestone_api::Error;
use lodestone_api::model::{Session, UploadSession, UploadUrls, User, VersionSummary};

use super::*;
use crate::app::lodestone_account::KeyringError;
use crate::app::lodestone_account::keyring::Stored;
use crate::app::lodestone_account::tokens::{Backend, BoxFuture};

/// A token backend whose session never needs a refresh.
struct Tokens;

impl Backend for Tokens {
    fn refresh(&self, _: String) -> BoxFuture<Result<Session, Error>> {
        unreachable!("the test session lasts the whole test")
    }
    fn logout(&self, _: String) -> BoxFuture<Result<(), Error>> {
        Box::pin(async { Ok(()) })
    }
    fn store(&self, _: Stored) -> BoxFuture<Result<(), KeyringError>> {
        Box::pin(async { Ok(()) })
    }
    fn delete(&self) -> BoxFuture<Result<(), KeyringError>> {
        Box::pin(async { Ok(()) })
    }
}

async fn tokens() -> TokenSource {
    let tokens = TokenSource::new(Arc::new(Tokens));
    let user: User = serde_json::from_str(
        r#"{"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": "Alex",
            "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}"#,
    )
    .unwrap();
    let session = Session {
        access_token: "access".into(),
        token_type: "Bearer".into(),
        expires_in: 3600,
        refresh_token: "refresh".into(),
        user,
    };
    let device = lodestone_api::model::GrantedDevice { id: 2, name: "Desk".into() };
    tokens.begin(session, device).await.unwrap();
    tokens
}

fn api_error(code: &str, missing: Vec<String>) -> Error {
    Error::Api {
        status: 409,
        code: ErrorCode::from_code(code),
        retry_after: None,
        missing,
        paths: Vec::new(),
        game: false,
    }
}

/// A stand-in for the API and storage. Blobs are "stored" by a PUT; a commit succeeds once every blob is stored.
#[derive(Default)]
struct Fake {
    /// Each blob's size, from the last begin.
    sizes: Mutex<HashMap<String, u64>>,
    stored: Mutex<HashSet<String>>,
    begins: AtomicU64,
    fresh: Mutex<Vec<String>>,
    commits: AtomicU64,
    puts: AtomicU64,
    /// The first commit loses this blob, as if the PUT never landed.
    lose_once: Mutex<Option<String>>,
    /// Storage refuses the first PUT.
    refuse_once: AtomicBool,
    /// The first commit answers this code.
    commit_fails_once: Mutex<Option<&'static str>>,
    /// Begin answers this code.
    begin_fails: Mutex<Option<&'static str>>,
    /// Every begin body, in order.
    begun: Mutex<Vec<Begin>>,
}

impl Fake {
    fn remaining(&self) -> Vec<BlobUpload> {
        let stored = self.stored.lock().unwrap();
        let mut blobs: Vec<BlobUpload> = self
            .sizes
            .lock()
            .unwrap()
            .iter()
            .filter(|(sha, _)| !stored.contains(*sha))
            .map(|(sha, size)| blob(sha, *size))
            .collect();
        blobs.sort_by(|a, b| a.sha256.cmp(&b.sha256));
        blobs
    }
}

fn blob(sha256: &str, size: u64) -> BlobUpload {
    serde_json::from_value(serde_json::json!({
        "sha256": sha256, "size": size, "url": format!("https://blobs.test/{sha256}"), "headers": {}
    }))
    .unwrap()
}

fn version(id: u64) -> VersionSummary {
    serde_json::from_value(serde_json::json!({
        "id": id, "created_at": "2026-12-14T21:00:00+00:00", "file_count": 2, "total_bytes": 5, "pushed_by": "Alex",
        "minecraft_version": "1.21.1", "loader": "fabric", "loader_version": "0.16.9", "message": null,
        "parent_version_id": null, "source_request_id": null
    }))
    .unwrap()
}

impl SyncApi for Fake {
    fn begin(&self, _: String, _: u64, body: Begin) -> BoxFuture<Result<UploadSession, Error>> {
        let number = self.begins.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(code) = *self.begin_fails.lock().unwrap() {
            return Box::pin(async move { Err(api_error(code, Vec::new())) });
        }
        self.begun.lock().unwrap().push(body.clone());
        let files = match &body {
            Begin::Version(body) => &body.files,
            Begin::Request(body) | Begin::Update(_, body) => &body.files,
        };
        *self.sizes.lock().unwrap() = files.iter().map(|file| (file.sha256.clone(), file.size)).collect();
        self.stored.lock().unwrap().clear();
        let uploads = self.remaining();
        Box::pin(async move {
            Ok(UploadSession {
                upload_id: format!("upload-{number}"),
                expires_at: "2099-01-01T00:00:00+00:00".into(),
                reused: 0,
                uploads,
            })
        })
    }

    fn fresh_urls(&self, _: String, _: u64, upload_id: String) -> BoxFuture<Result<UploadUrls, Error>> {
        self.fresh.lock().unwrap().push(upload_id);
        let uploads = self.remaining();
        Box::pin(async move {
            Ok(UploadUrls {
                expires_at: "2099-01-01T00:00:00+00:00".into(),
                uploads,
            })
        })
    }

    fn commit(&self, _: String, _: u64, _: String) -> BoxFuture<Result<Committed, Error>> {
        let number = self.commits.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(code) = self.commit_fails_once.lock().unwrap().take() {
            return Box::pin(async move { Err(api_error(code, Vec::new())) });
        }
        if let Some(lost) = self.lose_once.lock().unwrap().take() {
            self.stored.lock().unwrap().remove(&lost);
        }
        let missing: Vec<String> = self.remaining().into_iter().map(|blob| blob.sha256).collect();
        Box::pin(async move {
            if missing.is_empty() {
                Ok(Committed::Version { version: version(number) })
            } else {
                Err(api_error("upload_incomplete", missing))
            }
        })
    }

    fn put(&self, upload: BlobUpload, file: PathBuf, sent: Arc<AtomicU64>) -> BoxFuture<Result<(), PutFailure>> {
        self.puts.fetch_add(1, Ordering::SeqCst);
        if self.refuse_once.swap(false, Ordering::SeqCst) {
            return Box::pin(async { Err(PutFailure::Refused) });
        }
        assert!(file.is_file(), "{} is not a file", file.display());
        self.stored.lock().unwrap().insert(upload.sha256.clone());
        sent.fetch_add(upload.size, Ordering::Relaxed);
        Box::pin(async { Ok(()) })
    }
}

fn instance(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-push-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    std::fs::create_dir_all(dir.join("config")).unwrap();
    std::fs::create_dir_all(dir.join("saves")).unwrap();
    std::fs::write(dir.join("mods/sodium.jar"), "aaa").unwrap();
    std::fs::write(dir.join("config/sodium.toml"), "bb").unwrap();
    std::fs::write(dir.join("saves/level.dat"), "not synced").unwrap();
    dir
}

fn request(dir: &Path) -> PushRequest {
    PushRequest {
        instance_dir: dir.to_path_buf(),
        target: Target {
            cloud_id: 7,
            base_version_id: Some(3),
            device_id: Some(2),
            minecraft_version: "1.21.1".into(),
            loader: Loader::Fabric,
            loader_version: Some("0.16.9".into()),
            message: Some("Add Sodium".into()),
            kind: Kind::Version,
        },
    }
}

async fn run(fake: &Arc<Fake>, dir: &Path) -> Result<Committed, PushError> {
    push_with(fake.clone(), request(dir), tokens().await, Arc::new(AtomicBool::new(false))).await
}

#[tokio::test]
async fn a_push_sends_each_synced_blob_and_commits() {
    let dir = instance("happy");
    let fake = Arc::new(Fake::default());
    let Committed::Version { version } = run(&fake, &dir).await.unwrap() else {
        panic!("a push of the main line writes a version")
    };
    assert_eq!(version.id, 1);
    assert_eq!(fake.begins.load(Ordering::SeqCst), 1);
    // The two synced files; the save is not synced.
    assert_eq!(fake.sizes.lock().unwrap().len(), 2);
    assert_eq!(fake.puts.load(Ordering::SeqCst), 2);
    assert!(journal::load(&dir).is_none());
    assert!(HashCache::file_path(&dir).is_file());
}

#[tokio::test]
async fn a_blob_the_commit_finds_missing_is_sent_again_on_fresh_addresses() {
    let dir = instance("lost");
    let fake = Arc::new(Fake::default());
    *fake.lose_once.lock().unwrap() = Some(lodestone_sync_sha("aaa"));
    run(&fake, &dir).await.unwrap();
    assert_eq!(fake.commits.load(Ordering::SeqCst), 2);
    assert_eq!(*fake.fresh.lock().unwrap(), vec!["upload-1".to_owned()]);
    assert_eq!(fake.puts.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_refused_address_is_replaced_without_beginning_again() {
    let dir = instance("refused");
    let fake = Arc::new(Fake::default());
    fake.refuse_once.store(true, Ordering::SeqCst);
    run(&fake, &dir).await.unwrap();
    assert_eq!(fake.begins.load(Ordering::SeqCst), 1);
    assert_eq!(*fake.fresh.lock().unwrap(), vec!["upload-1".to_owned()]);
}

#[tokio::test]
async fn an_interrupted_push_carries_on_with_its_session() {
    let dir = instance("resume");
    let fake = Arc::new(Fake::default());
    *fake.commit_fails_once.lock().unwrap() = Some("storage_unavailable");
    assert_eq!(run(&fake, &dir).await, Err(PushError::Unreachable));
    assert_eq!(interrupted(&dir), Some(request(&dir).target));

    run(&fake, &dir).await.unwrap();
    assert_eq!(fake.begins.load(Ordering::SeqCst), 1);
    assert_eq!(*fake.fresh.lock().unwrap(), vec!["upload-1".to_owned()]);
    assert!(interrupted(&dir).is_none());
}

#[tokio::test]
async fn a_changed_file_begins_a_new_session() {
    let dir = instance("changed");
    let fake = Arc::new(Fake::default());
    *fake.commit_fails_once.lock().unwrap() = Some("storage_unavailable");
    run(&fake, &dir).await.unwrap_err();
    std::fs::write(dir.join("config/sodium.toml"), "changed").unwrap();
    run(&fake, &dir).await.unwrap();
    assert_eq!(fake.begins.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_expired_session_is_begun_again() {
    let dir = instance("expired");
    let fake = Arc::new(Fake::default());
    *fake.commit_fails_once.lock().unwrap() = Some("upload_expired");
    run(&fake, &dir).await.unwrap();
    assert_eq!(fake.begins.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_newer_cloud_version_stops_the_push_and_drops_the_journal() {
    let dir = instance("conflict");
    let fake = Arc::new(Fake::default());
    *fake.commit_fails_once.lock().unwrap() = Some("version_conflict");
    assert_eq!(run(&fake, &dir).await, Err(PushError::VersionConflict));
    assert!(interrupted(&dir).is_none());

    *fake.begin_fails.lock().unwrap() = Some("quota_exceeded");
    assert_eq!(run(&fake, &dir).await, Err(PushError::QuotaExceeded));
}

#[tokio::test]
async fn a_path_that_cannot_be_written_everywhere_stops_the_push() {
    let dir = instance("problem");
    std::fs::write(dir.join("mods/CON.jar"), "x").unwrap();
    let fake = Arc::new(Fake::default());
    assert!(matches!(run(&fake, &dir).await, Err(PushError::Problems(_))));
    assert_eq!(fake.begins.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_cancelled_push_sends_nothing() {
    let dir = instance("cancelled");
    let fake = Arc::new(Fake::default());
    let cancel = Arc::new(AtomicBool::new(true));
    let result = push_with(fake.clone(), request(&dir), tokens().await, cancel).await;
    assert_eq!(result, Err(PushError::Cancelled));
    assert_eq!(fake.begins.load(Ordering::SeqCst), 0);
}

/// The SHA-256 the manifest gives `bytes`, through the manifest builder itself.
fn lodestone_sync_sha(bytes: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lodestone-push-sha-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    std::fs::write(dir.join("mods/x"), bytes).unwrap();
    let built = lodestone_sync::build(&dir, &mut HashCache::new(), &AtomicBool::new(false), |_| {}).unwrap();
    built.files[0].sha256.clone()
}

#[tokio::test]
async fn a_proposal_begins_through_the_request_route_with_its_title() {
    let dir = instance("proposal");
    let fake = Arc::new(Fake::default());
    let mut proposal = request(&dir);
    proposal.target.kind = Kind::Request {
        title: "Add Sodium".into(),
        description: Some("Faster".into()),
    };
    push_with(fake.clone(), proposal, tokens().await, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    let begun = fake.begun.lock().unwrap();
    let Begin::Request(body) = &begun[0] else {
        panic!("a proposal opens a request, not a version")
    };
    assert_eq!(body.title.as_deref(), Some("Add Sodium"));
    assert_eq!(body.base_version_id, Some(3));
    assert_eq!(body.files.len(), 2);
}

#[test]
fn an_update_keeps_the_title_it_leaves_out() {
    let mut target = request(Path::new(".")).target;
    target.kind = Kind::Update {
        request_id: 9,
        title: None,
        description: None,
    };
    match begin_body(&target, Vec::new()) {
        Begin::Update(9, body) => assert!(body.title.is_none()),
        other => panic!("an update begins on its request: {other:?}"),
    }
}
