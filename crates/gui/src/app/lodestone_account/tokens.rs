//! The Lodestone tokens: the short-lived access token every call sends, and the refresh token that renews it.
//!
//! [`TokenSource`] is the one holder of both. It is a cheap clone, so a background job (a push, a pull) takes one and asks
//! for an access token whenever it needs one, rather than keeping a token that runs out during a long run. A refresh runs
//! while the source's lock is held, so only one is ever in flight: the API spends a refresh token once, and a token used
//! again more than 10 seconds later revokes the whole session. Callers that ask during a refresh wait for it and get its
//! token. The rotated refresh token reaches the keyring under the same lock, so an older one never lands after a newer.
//!
//! The network and the keyring sit behind [`Backend`], so the rules here are tested without either.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lodestone_api::model::{GrantedDevice, Session, User};
use lodestone_api::{Client, Error};
use tokio::sync::Mutex;
use tracing::{info, warn};

use super::USER_AGENT;
use super::keyring::{self, KeyringError, Stored};

/// A future a [`Backend`] returns.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// An access token with less than this left is refreshed before it is handed out, so a call never starts with a token
/// that runs out on the way.
pub const MARGIN: Duration = Duration::from_secs(60);

/// What the tokens need from outside: the API's refresh and logout, and the keyring.
pub trait Backend: Send + Sync + 'static {
    fn refresh(&self, refresh_token: String) -> BoxFuture<Result<Session, Error>>;
    fn logout(&self, refresh_token: String) -> BoxFuture<Result<(), Error>>;
    fn store(&self, stored: Stored) -> BoxFuture<Result<(), KeyringError>>;
    fn delete(&self) -> BoxFuture<Result<(), KeyringError>>;
}

/// The real backend: the Lodestone API and the OS keyring, whose calls run on the blocking pool.
pub struct Live {
    client: Client,
}

impl Live {
    pub fn new() -> Self {
        Self {
            client: Client::new(lodestone_api::default_base_url(), USER_AGENT),
        }
    }
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs a blocking keyring call on the blocking pool.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, KeyringError> + Send + 'static) -> Result<T, KeyringError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(KeyringError::Unavailable(error.to_string())))
}

impl Backend for Live {
    fn refresh(&self, refresh_token: String) -> BoxFuture<Result<Session, Error>> {
        let client = self.client.clone();
        Box::pin(async move { client.refresh(&refresh_token).await })
    }

    fn logout(&self, refresh_token: String) -> BoxFuture<Result<(), Error>> {
        let client = self.client.clone();
        Box::pin(async move { client.logout(&refresh_token).await })
    }

    fn store(&self, stored: Stored) -> BoxFuture<Result<(), KeyringError>> {
        Box::pin(blocking(move || keyring::store(&stored)))
    }

    fn delete(&self) -> BoxFuture<Result<(), KeyringError>> {
        Box::pin(blocking(keyring::delete))
    }
}

/// Why no access token could be handed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// No account is signed in, or the API ended the session (the refresh token was revoked, reused or expired). The
    /// session is already forgotten and its keyring entry removed.
    SignedOut,
    /// The API could not be reached. The session is kept for the next try.
    Unreachable,
    /// The refresh failed for another reason. The session is kept.
    Other(String),
}

/// The session the source holds.
struct Held {
    /// The access token and when it runs out. `None` for a session restored from the keyring, which refreshes first.
    access: Option<(String, Instant)>,
    stored: Stored,
}

impl Held {
    fn fresh_token(&self, now: Instant) -> Option<&str> {
        let (token, expires_at) = self.access.as_ref()?;
        (*expires_at > now + MARGIN).then_some(token.as_str())
    }
}

/// The holder of the Lodestone tokens. Clones share one session.
#[derive(Clone)]
pub struct TokenSource {
    held: Arc<Mutex<Option<Held>>>,
    backend: Arc<dyn Backend>,
}

impl fmt::Debug for TokenSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenSource")
    }
}

impl Default for TokenSource {
    fn default() -> Self {
        Self::new(Arc::new(Live::new()))
    }
}

impl TokenSource {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self {
            held: Arc::new(Mutex::new(None)),
            backend,
        }
    }

    /// Holds the session a sign-in just received, and keeps it in the keyring. The session is held even when the keyring
    /// fails, so the account works until the launcher closes; the error says why it will not last longer.
    pub async fn begin(&self, session: Session, device: GrantedDevice) -> Result<(), KeyringError> {
        let mut held = self.held.lock().await;
        let stored = Stored {
            refresh_token: session.refresh_token,
            user: session.user,
            device,
        };
        *held = Some(Held {
            access: Some((session.access_token, Instant::now() + Duration::from_secs(session.expires_in))),
            stored: stored.clone(),
        });
        self.backend.store(stored).await
    }

    /// Holds a session an earlier run kept. It has no access token, so the first call refreshes.
    pub async fn restore(&self, stored: Stored) {
        *self.held.lock().await = Some(Held { access: None, stored });
    }

    /// An access token with more than [`MARGIN`] left, refreshing first when the one held has less.
    pub async fn access_token(&self) -> Result<String, TokenError> {
        let mut held = self.held.lock().await;
        if let Some(token) = held.as_ref().and_then(|held| held.fresh_token(Instant::now())) {
            return Ok(token.to_owned());
        }
        self.refresh_locked(&mut held).await?;
        held.as_ref()
            .and_then(|held| held.access.as_ref())
            .map(|(token, _)| token.clone())
            .ok_or(TokenError::SignedOut)
    }

    /// Refreshes now, whatever the access token has left, and returns the account as the API sees it. A launcher that
    /// starts with a kept session calls this once, to learn at once whether the session still stands.
    pub async fn refresh_now(&self) -> Result<User, TokenError> {
        let mut held = self.held.lock().await;
        self.refresh_locked(&mut held).await?;
        held.as_ref().map(|held| held.stored.user.clone()).ok_or(TokenError::SignedOut)
    }

    /// Forgets the session and removes it from the keyring, then ends it on the server. A failed logout is only logged:
    /// the launcher holds no token either way.
    pub async fn sign_out(&self) {
        let taken = {
            let mut held = self.held.lock().await;
            let taken = held.take();
            if let Err(error) = self.backend.delete().await {
                warn!("The Lodestone session could not be removed from the keyring: {error}");
            }
            taken
        };
        if let Some(held) = taken
            && let Err(error) = self.backend.logout(held.stored.refresh_token).await
        {
            warn!("The Lodestone logout failed: {error}");
        }
    }

    /// The refresh, run while the caller holds the lock.
    async fn refresh_locked(&self, slot: &mut Option<Held>) -> Result<(), TokenError> {
        let Some(held) = slot.as_mut() else {
            return Err(TokenError::SignedOut);
        };
        match self.backend.refresh(held.stored.refresh_token.clone()).await {
            Ok(session) => {
                held.access = Some((session.access_token, Instant::now() + Duration::from_secs(session.expires_in)));
                held.stored.refresh_token = session.refresh_token;
                held.stored.user = session.user;
                if let Err(error) = self.backend.store(held.stored.clone()).await {
                    warn!("The rotated Lodestone token could not be kept: {error}");
                }
                Ok(())
            }
            Err(error) if error.needs_sign_in() => {
                info!("The Lodestone session ended: {error}");
                *slot = None;
                if let Err(error) = self.backend.delete().await {
                    warn!("The ended Lodestone session could not be removed from the keyring: {error}");
                }
                Err(TokenError::SignedOut)
            }
            Err(Error::Network(error)) => {
                warn!("The Lodestone API could not be reached to refresh: {error}");
                Err(TokenError::Unreachable)
            }
            Err(error) => {
                warn!("The Lodestone refresh failed: {error}");
                Err(TokenError::Other(error.to_string()))
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/app/lodestone_account/tokens.rs"]
mod tests;
