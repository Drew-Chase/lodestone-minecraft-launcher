use std::sync::Mutex as StdMutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use lodestone_api::ErrorCode;

use super::*;

/// A backend that answers refreshes from a script and records what reached the keyring.
#[derive(Default)]
struct Fake {
    refreshes: AtomicUsize,
    /// The answer for each refresh: `None` rotates the token, `Some(code)` fails with that API code.
    failure: StdMutex<Option<ErrorCode>>,
    unreadable: StdMutex<bool>,
    stored: StdMutex<Vec<String>>,
    deleted: AtomicUsize,
    logouts: StdMutex<Vec<String>>,
}

fn user() -> User {
    serde_json::from_str(
        r#"{"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": "Alex",
            "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}"#,
    )
    .unwrap()
}

fn session(access: &str, refresh: &str, expires_in: u64) -> Session {
    Session {
        access_token: access.into(),
        token_type: "Bearer".into(),
        expires_in,
        refresh_token: refresh.into(),
        user: user(),
    }
}

fn device() -> GrantedDevice {
    GrantedDevice { id: 3, name: "Desk".into() }
}

fn api_error(code: ErrorCode) -> Error {
    Error::Api {
        status: 401,
        code,
        retry_after: None,
        missing: Vec::new(),
        paths: Vec::new(),
        game: false,
    }
}

impl Backend for Fake {
    fn refresh(&self, refresh_token: String) -> BoxFuture<Result<Session, Error>> {
        let count = self.refreshes.fetch_add(1, Ordering::SeqCst) + 1;
        let failure = self.failure.lock().unwrap().clone();
        let unreadable = *self.unreadable.lock().unwrap();
        Box::pin(async move {
            // Long enough that every caller started meanwhile is waiting on the lock.
            tokio::time::sleep(Duration::from_millis(20)).await;
            if unreadable {
                return Err(Error::Body(serde_json::from_str::<u8>("x").unwrap_err()));
            }
            match failure {
                Some(code) => Err(api_error(code)),
                None => Ok(session(&format!("access-{count}"), &format!("{refresh_token}+"), 900)),
            }
        })
    }

    fn logout(&self, refresh_token: String) -> BoxFuture<Result<(), Error>> {
        self.logouts.lock().unwrap().push(refresh_token);
        Box::pin(async { Ok(()) })
    }

    fn store(&self, stored: Stored) -> BoxFuture<Result<(), KeyringError>> {
        self.stored.lock().unwrap().push(stored.refresh_token);
        Box::pin(async { Ok(()) })
    }

    fn delete(&self) -> BoxFuture<Result<(), KeyringError>> {
        self.deleted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

fn source() -> (TokenSource, Arc<Fake>) {
    let fake = Arc::new(Fake::default());
    (TokenSource::new(fake.clone()), fake)
}

fn kept() -> Stored {
    Stored {
        refresh_token: "r0".into(),
        user: user(),
        device: device(),
    }
}

#[tokio::test]
async fn a_fresh_token_is_handed_out_without_a_refresh() {
    let (tokens, fake) = source();
    tokens.begin(session("a0", "r0", 900), device()).await.unwrap();
    assert_eq!(tokens.access_token().await.unwrap(), "a0");
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 0);
    assert_eq!(*fake.stored.lock().unwrap(), vec!["r0".to_owned()]);
}

#[tokio::test]
async fn a_token_near_its_end_is_refreshed_and_the_new_refresh_token_kept() {
    let (tokens, fake) = source();
    tokens.begin(session("a0", "r0", 30), device()).await.unwrap();
    assert_eq!(tokens.access_token().await.unwrap(), "access-1");
    assert_eq!(*fake.stored.lock().unwrap(), vec!["r0".to_owned(), "r0+".to_owned()]);
}

#[tokio::test]
async fn callers_at_the_same_time_share_one_refresh() {
    let (tokens, fake) = source();
    tokens.restore(kept()).await;
    let calls = (0..8).map(|_| {
        let tokens = tokens.clone();
        tokio::spawn(async move { tokens.access_token().await })
    });
    let answers = futures_join(calls).await;
    assert!(answers.iter().all(|answer| answer.as_deref() == Ok("access-1")), "{answers:?}");
    assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
}

async fn futures_join(handles: impl Iterator<Item = tokio::task::JoinHandle<Result<String, TokenError>>>) -> Vec<Result<String, TokenError>> {
    let mut answers = Vec::new();
    for handle in handles {
        answers.push(handle.await.unwrap());
    }
    answers
}

#[tokio::test]
async fn a_reused_or_revoked_token_signs_out_and_removes_the_entry() {
    for code in [ErrorCode::RefreshReused, ErrorCode::RefreshInvalid, ErrorCode::RefreshExpired] {
        let (tokens, fake) = source();
        tokens.restore(kept()).await;
        *fake.failure.lock().unwrap() = Some(code);
        assert_eq!(tokens.access_token().await, Err(TokenError::SignedOut));
        assert_eq!(fake.deleted.load(Ordering::SeqCst), 1);
        // The session is gone, so the next caller does not spend the token again.
        assert_eq!(tokens.access_token().await, Err(TokenError::SignedOut));
        assert_eq!(fake.refreshes.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn another_failure_keeps_the_session_for_the_next_try() {
    let (tokens, fake) = source();
    tokens.restore(kept()).await;
    *fake.unreadable.lock().unwrap() = true;
    assert!(matches!(tokens.access_token().await, Err(TokenError::Other(_))));
    assert_eq!(fake.deleted.load(Ordering::SeqCst), 0);
    *fake.unreadable.lock().unwrap() = false;
    assert_eq!(tokens.access_token().await.unwrap(), "access-2");
}

#[tokio::test]
async fn refresh_now_returns_the_account() {
    let (tokens, _) = source();
    tokens.restore(kept()).await;
    assert_eq!(tokens.refresh_now().await.unwrap().username.as_deref(), Some("Alex"));
}

#[tokio::test]
async fn sign_out_forgets_removes_and_logs_out_with_the_newest_token() {
    let (tokens, fake) = source();
    tokens.begin(session("a0", "r0", 30), device()).await.unwrap();
    tokens.access_token().await.unwrap();
    tokens.sign_out().await;
    assert_eq!(*fake.logouts.lock().unwrap(), vec!["r0+".to_owned()]);
    assert_eq!(fake.deleted.load(Ordering::SeqCst), 1);
    assert_eq!(tokens.access_token().await, Err(TokenError::SignedOut));
}
