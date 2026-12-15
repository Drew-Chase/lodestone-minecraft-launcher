use lodestone_api::Error;
use lodestone_api::model::{Session, User};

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

const SHA_A: &str = "9834876dcfb05cb167a5c24953eba58c4ac89b1adf57f28f2f9d09af107ee8f0"; // "aaa"
const SHA_C: &str = "2e7d2c03a9507ae265ecf5b5356885a53393a2029d241394997265a1a25aefc6"; // "c"

/// A stand-in for the API and storage that serves fixed bytes for each digest.
#[derive(Default)]
struct Fake {
    files: Vec<VersionFile>,
    fetches: AtomicU64,
    /// Fetches answer this failure.
    broken: bool,
}

impl PullApi for Fake {
    fn version(&self, _: String, _: u64, _: Option<u64>) -> BoxFuture<Result<VersionDetail, Error>> {
        let detail = VersionDetail {
            version: serde_json::from_value(serde_json::json!({
                "id": 5, "created_at": "2026-12-14T21:00:00+00:00", "file_count": 2, "total_bytes": 4, "pushed_by": "Alex"
            }))
            .unwrap(),
            files: self.files.clone(),
        };
        Box::pin(async move { Ok(detail) })
    }

    fn fetch(&self, file: VersionFile, path: PathBuf, received: Arc<AtomicU64>) -> BoxFuture<Result<(), String>> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        let broken = self.broken;
        Box::pin(async move {
            if broken {
                return Err("the store is down".into());
            }
            let bytes = if file.sha256 == SHA_A { "aaa" } else { "c" };
            std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
            received.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            Ok(())
        })
    }
}

fn file(path: &str, sha256: &str, size: u64) -> VersionFile {
    VersionFile {
        path: path.into(),
        sha256: sha256.into(),
        size,
        mtime_ms: 0,
        url: "https://store.test/x".into(),
    }
}

fn instance(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-pull-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("mods")).unwrap();
    dir
}

async fn run(fake: Fake, dir: &Path) -> Result<Pulled, PullError> {
    let request = PullRequest {
        instance_dir: dir.to_path_buf(),
        cloud_id: 7,
        version_id: None,
    };
    pull_with(Arc::new(fake), request, tokens().await, Arc::new(AtomicBool::new(false))).await
}

#[tokio::test]
async fn a_pull_writes_the_version_removes_what_it_placed_and_keeps_the_players_files() {
    let dir = instance("happy");
    std::fs::write(dir.join("mods/mine.jar"), "mine").unwrap();
    std::fs::write(dir.join("mods/old.jar"), "old").unwrap();
    let mut placed = Placed::default();
    placed.files.insert("mods/old.jar".into(), lodestone_net::download::sha256_hex(b"old"));
    std::fs::create_dir_all(dir.join(".lodestone")).unwrap();
    std::fs::write(placed_path(&dir), serde_json::to_vec(&placed).unwrap()).unwrap();

    let fake = Fake {
        files: vec![
            file("mods/a.jar", SHA_A, 3),
            file("config/a-copy.txt", SHA_A, 3),
            file("config/c.toml", SHA_C, 1),
        ],
        ..Fake::default()
    };
    let pulled = run(fake, &dir).await.unwrap();
    assert_eq!(pulled.version.id, 5);
    assert_eq!((pulled.written, pulled.removed), (3, 1));
    assert_eq!(std::fs::read_to_string(dir.join("mods/a.jar")).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(dir.join("config/a-copy.txt")).unwrap(), "aaa");
    assert_eq!(std::fs::read_to_string(dir.join("config/c.toml")).unwrap(), "c");
    assert!(dir.join("mods/mine.jar").is_file());
    assert!(!dir.join("mods/old.jar").exists());
    assert!(!staging_dir(&dir).exists());
    assert_eq!(load_placed(&dir).version_id, Some(5));
}

#[tokio::test]
async fn a_second_pull_of_the_same_version_fetches_nothing() {
    let dir = instance("again");
    let files = vec![file("mods/a.jar", SHA_A, 3)];
    run(
        Fake {
            files: files.clone(),
            ..Fake::default()
        },
        &dir,
    )
    .await
    .unwrap();
    let fake = Arc::new(Fake { files, ..Fake::default() });
    let request = PullRequest {
        instance_dir: dir.clone(),
        cloud_id: 7,
        version_id: None,
    };
    let pulled = pull_with(fake.clone(), request, tokens().await, Arc::new(AtomicBool::new(false)))
        .await
        .unwrap();
    assert_eq!(pulled.written, 0);
    assert_eq!(fake.fetches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_failed_download_leaves_the_instance_as_it_was() {
    let dir = instance("broken");
    std::fs::write(dir.join("mods/a.jar"), "old bytes").unwrap();
    let fake = Fake {
        files: vec![file("mods/a.jar", SHA_A, 3)],
        broken: true,
        ..Fake::default()
    };
    assert!(matches!(run(fake, &dir).await, Err(PullError::Download(_))));
    assert_eq!(std::fs::read_to_string(dir.join("mods/a.jar")).unwrap(), "old bytes");
    assert!(!staging_dir(&dir).exists());
}

#[tokio::test]
async fn a_cancelled_pull_moves_nothing_into_place() {
    let dir = instance("cancelled");
    let request = PullRequest {
        instance_dir: dir.clone(),
        cloud_id: 7,
        version_id: None,
    };
    let fake = Fake {
        files: vec![file("mods/a.jar", SHA_A, 3)],
        ..Fake::default()
    };
    let result = pull_with(Arc::new(fake), request, tokens().await, Arc::new(AtomicBool::new(true))).await;
    assert_eq!(result, Err(PullError::Cancelled));
    assert!(!dir.join("mods/a.jar").exists());
}

#[tokio::test]
async fn a_version_with_an_unsafe_path_touches_nothing() {
    let dir = instance("unsafe");
    let fake = Fake {
        files: vec![file("options.txt", SHA_C, 1)],
        ..Fake::default()
    };
    assert_eq!(run(fake, &dir).await, Err(PullError::Unsafe("options.txt".into())));
    assert!(!dir.join("options.txt").exists());
}
