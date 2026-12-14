//! The Lodestone account: the launcher's sign-in to the Lodestone website, by device code.
//!
//! Sign in starts a device sign-in, shows its code, opens the website's approval page, and polls until the person approves
//! it there, denies it, or the code runs out ([`sign_in`]). The poll runs as a sipper on its own task, so the UI thread
//! never waits on the network, and Cancel aborts it.
//!
//! The approved session goes to [`tokens::TokenSource`], which hands out access tokens and refreshes one at a time, and
//! its refresh token to the OS keyring ([`keyring`]). A launcher that starts with a kept session shows the account at once
//! and refreshes in the background; if the API has ended the session, the card says so and offers a new sign-in.
//!
//! Known gap: a crash between the API rotating the refresh token and the keyring write keeps the old token, and the next
//! start is signed out.

pub mod keyring;
pub mod sign_in;
pub mod tokens;

use iced::Task;
use iced::task::Handle;
use lodestone_api::Error;
use lodestone_api::model::{DeviceGrant, GrantedDevice, User};
use tracing::{info, warn};

pub use self::keyring::{KeyringError, Stored};
pub use self::sign_in::*;
pub use self::tokens::{TokenError, TokenSource};
use crate::app::lang;

/// How the launcher names itself to the API.
const USER_AGENT: &str = concat!("lodestone_launcher/", env!("CARGO_PKG_VERSION"));

/// How the launcher names itself to the API, for the other jobs that call it.
pub fn user_agent() -> &'static str {
    USER_AGENT
}

/// Where the Lodestone sign-in stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum State {
    /// No Lodestone account is signed in.
    #[default]
    SignedOut,
    /// The sign-in is asking the API for a code.
    Starting,
    /// The code is shown, and the launcher polls until it is approved.
    Waiting {
        user_code: String,
        verification_uri: String,
        verification_uri_complete: String,
    },
    /// An account is signed in. Its tokens are in the [`TokenSource`].
    SignedIn { user: Box<User>, device: GrantedDevice },
    /// The sign-in ended without a session, or the API ended the session.
    Failed(Failure),
}

/// Why a sign-in ended without a session. The text is looked up when it is shown, so it follows the language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The code ran out before it was approved, or was already used.
    Expired,
    /// The sign-in was denied on the website.
    Denied,
    /// The plan's device allowance is full. `devices_page` is the website page where a device can be removed.
    DeviceLimit { devices_page: String },
    /// The API could not be reached to start the sign-in.
    Unreachable,
    /// The API ended a session that was signed in: its refresh token was revoked, reused or expired.
    SessionEnded,
    /// Anything else, with the API's code or the error, for the line shown and the log.
    Other(String),
}

impl Failure {
    /// The reason as the card shows it.
    pub fn reason(&self) -> String {
        match self {
            Failure::Expired => lang::t("settings.lodestone.failed.expired").to_owned(),
            Failure::Denied => lang::t("settings.lodestone.failed.denied").to_owned(),
            Failure::DeviceLimit { .. } => lang::t("settings.lodestone.failed.device_limit").to_owned(),
            Failure::Unreachable => lang::t("settings.lodestone.failed.unreachable").to_owned(),
            Failure::SessionEnded => lang::t("settings.lodestone.failed.session_ended").to_owned(),
            Failure::Other(error) => lang::t_with("settings.lodestone.failed.other", &[("error", error.as_str())]),
        }
    }

    /// Why a start failed.
    fn of_start(error: &Error) -> Self {
        match error {
            Error::Network(_) => Failure::Unreachable,
            Error::Api { code, .. } => Failure::Other(code.to_string()),
            Error::Body(error) => Failure::Other(error.to_string()),
        }
    }
}

/// What the Lodestone account card's controls ask for. The Settings page sends them, and the root hands them here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Starts a sign-in, or starts one again after a failure.
    SignIn,
    /// Puts the code shown on the clipboard.
    CopyCode,
    /// Opens the approval page again.
    OpenBrowser,
    /// Stops the sign-in under way.
    Cancel,
    /// Ends the session.
    SignOut,
    /// Opens the website page where a device can be removed, after a device limit failure.
    OpenDevicesPage,
}

/// The Lodestone account's messages: the card's actions, and what the sign-in, the keyring and the tokens report.
#[derive(Debug, Clone)]
pub enum Message {
    Action(Action),
    /// The sign-in `generation` has its code.
    Prompt {
        generation: u64,
        prompt: Prompt,
    },
    /// The sign-in `generation` ended.
    Finished {
        generation: u64,
        result: Result<Box<DeviceGrant>, Failure>,
    },
    /// What the keyring held at startup.
    Restored(Result<Option<Box<Stored>>, KeyringError>),
    /// The first refresh of a kept session answered, with the account as the API sees it.
    Validated(Result<Box<User>, TokenError>),
    /// A new session was written to the keyring, or could not be.
    Kept(Result<(), KeyringError>),
    /// A background job found the session ended (a [`TokenError::SignedOut`]).
    SessionEnded,
}

/// Whether the keyring keeps the sign-in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeyringStatus {
    /// Not tried yet.
    #[default]
    Unknown,
    Working,
    /// No keyring could be used, so the sign-in lasts until the launcher closes.
    Unavailable,
}

/// The Lodestone account's state in the root: where the sign-in stands, the task polling for it, and the tokens.
#[derive(Debug, Default)]
pub struct LodestoneAccount {
    state: State,
    /// Bumped by every sign-in and cancel, so a report from an earlier sign-in is dropped.
    generation: u64,
    /// The sign-in task under way, which Cancel aborts.
    running: Option<Handle>,
    tokens: TokenSource,
    keyring: KeyringStatus,
}

impl LodestoneAccount {
    /// Where the sign-in stands, for the card.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// True when no keyring could keep the sign-in, for the card's note.
    pub fn keyring_unavailable(&self) -> bool {
        self.keyring == KeyringStatus::Unavailable
    }

    /// The tokens, for a job that calls the API as the account.
    #[allow(dead_code, reason = "the push engine takes it once roadmap 3.6 wires it to the instance page")]
    pub fn tokens(&self) -> TokenSource {
        self.tokens.clone()
    }

    /// Reads the session an earlier run kept, off the UI thread. Startup calls this once.
    pub fn restore() -> Task<Message> {
        Task::perform(
            async {
                tokio::task::spawn_blocking(keyring::load)
                    .await
                    .unwrap_or_else(|error| Err(KeyringError::Unavailable(error.to_string())))
                    .map(|stored| stored.map(Box::new))
            },
            Message::Restored,
        )
    }

    /// Signs out whatever the state, for Clear local data: stops a sign-in under way, forgets the session and its keyring
    /// entry, and ends it on the server.
    pub fn clear(&mut self) -> Task<Message> {
        self.stop();
        self.state = State::SignedOut;
        let tokens = self.tokens.clone();
        Task::future(async move { tokens.sign_out().await }).discard()
    }

    /// Applies a message and returns the work it starts.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Action(action) => self.act(action),
            Message::Prompt { generation, prompt } => {
                if generation == self.generation && self.state == State::Starting {
                    self.state = State::Waiting {
                        user_code: prompt.user_code,
                        verification_uri: prompt.verification_uri,
                        verification_uri_complete: prompt.verification_uri_complete,
                    };
                }
                Task::none()
            }
            Message::Finished { generation, result } => self.finished(generation, result),
            Message::Restored(result) => self.restored(result),
            Message::Validated(result) => {
                match result {
                    Ok(user) => {
                        if let State::SignedIn { user: shown, .. } = &mut self.state {
                            *shown = user;
                        }
                    }
                    Err(TokenError::SignedOut) => self.session_ended(),
                    Err(error) => warn!("The kept Lodestone session could not be checked: {error:?}"),
                }
                Task::none()
            }
            Message::Kept(result) => {
                self.keyring = match result {
                    Ok(()) => KeyringStatus::Working,
                    Err(error) => {
                        warn!("The Lodestone session is kept in memory only: {error}");
                        KeyringStatus::Unavailable
                    }
                };
                Task::none()
            }
            Message::SessionEnded => {
                self.session_ended();
                Task::none()
            }
        }
    }

    fn finished(&mut self, generation: u64, result: Result<Box<DeviceGrant>, Failure>) -> Task<Message> {
        if generation != self.generation {
            return Task::none();
        }
        self.running = None;
        match result {
            Ok(grant) => {
                let DeviceGrant { session, device } = *grant;
                info!("Signed in to Lodestone on device {}", device.id);
                self.state = State::SignedIn {
                    user: Box::new(session.user.clone()),
                    device: device.clone(),
                };
                let tokens = self.tokens.clone();
                Task::perform(async move { tokens.begin(session, device).await }, Message::Kept)
            }
            Err(failure) => {
                warn!("The Lodestone sign-in ended: {failure:?}");
                self.state = State::Failed(failure);
                Task::none()
            }
        }
    }

    /// Shows a kept session at once and checks it in the background. A session kept while a sign-in has since started is
    /// left for that sign-in to replace.
    fn restored(&mut self, result: Result<Option<Box<Stored>>, KeyringError>) -> Task<Message> {
        let stored = match result {
            Ok(stored) => {
                self.keyring = KeyringStatus::Working;
                stored
            }
            Err(KeyringError::Unavailable(error)) => {
                warn!("No keyring keeps the Lodestone sign-in: {error}");
                self.keyring = KeyringStatus::Unavailable;
                None
            }
            Err(error @ KeyringError::Unreadable(_)) => {
                warn!("Ignoring the kept Lodestone session: {error}");
                self.keyring = KeyringStatus::Working;
                None
            }
        };
        let Some(stored) = stored else {
            return Task::none();
        };
        if self.state != State::SignedOut {
            return Task::none();
        }
        info!("Restoring the Lodestone sign-in on device {}", stored.device.id);
        self.state = State::SignedIn {
            user: Box::new(stored.user.clone()),
            device: stored.device.clone(),
        };
        let tokens = self.tokens.clone();
        Task::perform(
            async move {
                tokens.restore(*stored).await;
                tokens.refresh_now().await.map(Box::new)
            },
            Message::Validated,
        )
    }

    /// The API ended the session. The tokens are already forgotten; the card says why the account is gone.
    fn session_ended(&mut self) {
        if matches!(self.state, State::SignedIn { .. }) {
            info!("The Lodestone session ended; signing out");
            self.state = State::Failed(Failure::SessionEnded);
        }
    }

    fn act(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::SignIn => self.sign_in(),
            Action::CopyCode => match &self.state {
                State::Waiting { user_code, .. } => iced::clipboard::write(user_code.clone()),
                _ => Task::none(),
            },
            Action::OpenBrowser => match &self.state {
                State::Waiting {
                    verification_uri_complete, ..
                } => open_page(verification_uri_complete.clone()),
                _ => Task::none(),
            },
            Action::OpenDevicesPage => match &self.state {
                State::Failed(Failure::DeviceLimit { devices_page }) => open_page(devices_page.clone()),
                _ => Task::none(),
            },
            Action::Cancel => {
                if matches!(self.state, State::Starting | State::Waiting { .. }) {
                    info!("Lodestone sign-in cancelled");
                    self.stop();
                    self.state = State::SignedOut;
                }
                Task::none()
            }
            Action::SignOut => self.sign_out(),
        }
    }

    /// Starts a sign-in, unless one is under way or an account is signed in.
    fn sign_in(&mut self) -> Task<Message> {
        if !matches!(self.state, State::SignedOut | State::Failed(_)) {
            return Task::none();
        }
        self.stop();
        self.state = State::Starting;
        let generation = self.generation;
        let (task, handle) = Task::sip(
            device_sign_in(),
            move |prompt| Message::Prompt { generation, prompt },
            move |result| Message::Finished { generation, result },
        )
        .abortable();
        self.running = Some(handle);
        task
    }

    /// Forgets the session at once, and in the background removes it from the keyring and ends it on the server.
    fn sign_out(&mut self) -> Task<Message> {
        if !matches!(self.state, State::SignedIn { .. }) {
            return Task::none();
        }
        info!("Signing out of Lodestone");
        self.state = State::SignedOut;
        let tokens = self.tokens.clone();
        Task::future(async move { tokens.sign_out().await }).discard()
    }

    /// Aborts the sign-in under way, and moves to a new generation so nothing it already sent applies.
    fn stop(&mut self) {
        if let Some(handle) = self.running.take() {
            handle.abort();
        }
        self.generation = self.generation.wrapping_add(1);
    }
}

/// Opens `url` in the browser on the blocking pool. Only `http` and `https` addresses are opened; a failure is logged.
fn open_page(url: String) -> Task<Message> {
    Task::future(open_in_browser(url)).discard()
}

#[cfg(test)]
#[path = "../../../tests/app/lodestone_account/mod.rs"]
mod tests;
