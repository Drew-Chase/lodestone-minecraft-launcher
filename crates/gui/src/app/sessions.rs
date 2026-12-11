//! The accounts a launch plays as, and their Microsoft sessions.
//!
//! An instance may name its own account (`InstanceSettings.account`), which every launch of it plays as whatever account is
//! selected. The selected account's session is `self.account`. The fresh sessions of the other Microsoft accounts are kept
//! in `self.sessions`, so a second launch of a pinned instance does not sign in again.
//!
//! A refresh token is good for one use, so each account has at most one refresh running (`Games::start_refresh`, keyed by
//! `prepare::session_key`). Launches, skin changes and account switches that need an account's refresh all wait for that
//! one, and its result comes back as `SessionRefreshed` with the account's key.

use iced::Task;
use lodestone_minecraft_authentication::Session;
use tracing::{info, warn};

use super::auth::{RefreshError, stand_in_session};
use super::{Account, LodestoneAppMessage, LodestoneLauncher};
use crate::app::components::alert::Alert;
use crate::app::lang;
use crate::app::launch::prepare::{self, SessionCheck};
use crate::app::storage::{StoredAccount, StoredMicrosoft};

/// Why a launch has no account to play as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MissingAccount {
    /// Nobody is signed in.
    NobodySignedIn,
    /// The instance names an account that was signed out, by the name it was picked under.
    SignedOut(String),
}

impl LodestoneLauncher {
    /// The account a launch of the instance `id` plays as: the account the instance names, or the selected account when it
    /// names none. A pinned Microsoft account that is not selected plays on the session kept for it, or on a stand-in that is
    /// due for a refresh. A pin whose account was signed out never falls back to another account.
    pub(super) fn launch_account(&self, id: &str) -> Result<Account, MissingAccount> {
        let pin = self.library.instance(id).and_then(|instance| instance.settings.account.clone());
        let Some(pin) = pin.as_ref() else {
            return self.account.clone().ok_or(MissingAccount::NobodySignedIn);
        };
        let Some(index) = self.credentials.find(pin) else {
            return Err(MissingAccount::SignedOut(pin.username().to_owned()));
        };
        if self.credentials.primary_index() == Some(index)
            && let Some(account) = &self.account
        {
            return Ok(account.clone());
        }
        Ok(match &self.credentials.accounts[index] {
            StoredAccount::Offline { username } => Account::Offline { username: username.clone() },
            StoredAccount::Microsoft(microsoft) => Account::Microsoft {
                session: self
                    .sessions
                    .get(&microsoft.key())
                    .cloned()
                    .unwrap_or_else(|| stand_in_session(microsoft)),
            },
        })
    }

    /// Says why the launch of `id` has no account.
    pub(super) fn report_missing_account(&mut self, id: &str, missing: MissingAccount) -> Task<LodestoneAppMessage> {
        match missing {
            MissingAccount::NobodySignedIn => {
                warn!("Launch of {id} ignored: nobody is signed in");
                Task::none()
            }
            MissingAccount::SignedOut(name) => {
                warn!("Launch of {id} stopped: it plays as {name}, who is signed out");
                let reason = lang::t_with("launch.account_missing", &[("name", name.as_str())]);
                self.alerts
                    .show(Alert::error(lang::t_with("launch.failed", &[("error", reason.as_str())])))
                    .discard()
            }
        }
    }

    /// The key of the selected account's session, when it is a Microsoft account.
    pub(super) fn primary_key(&self) -> Option<String> {
        match &self.account {
            Some(Account::Microsoft { session }) => Some(prepare::session_key(session)),
            _ => None,
        }
    }

    /// Starts the refresh of the account `key`, which spends `token`, unless one is already running for that account;
    /// then the caller waits for that one. The result comes back as `SessionRefreshed`.
    pub(super) fn start_session_refresh(&mut self, key: String, token: String) -> Task<LodestoneAppMessage> {
        if !self.games.start_refresh(&key, token.clone()) {
            return Task::none();
        }
        info!("Refreshing the Microsoft session of {key}");
        let auth = self.auth.clone();
        Task::perform(
            async move { auth.login_with_refresh_token(&token).await.map_err(RefreshError::from) },
            move |result| LodestoneAppMessage::SessionRefreshed(key.clone(), result),
        )
    }

    /// Applies the result of the refresh of the account `key`. A switch to that account takes the session. The selected
    /// account keeps it when it still holds the token the refresh spent, and another kept account keeps it in `sessions`. The
    /// launches that waited then start again, and find the new session, or all fail with the reason when the refresh failed.
    /// The refresh that restores the sign-in at boot also fetches the restored profile's appearance, or reports why it failed.
    pub(super) fn session_refreshed(&mut self, key: String, result: Result<Session, RefreshError>) -> Task<LodestoneAppMessage> {
        let (spent, waiting) = self.games.finish_refresh(&key);
        let primary = self.primary_key().as_deref() == Some(key.as_str());
        // The refresh applies to the selected account only while its session still holds the token it spent.
        let current = spent.is_some_and(|token| self.signed_in_with_refresh_token(&token));
        let switch = self.switching_to.take_if(|(target, _)| *target == key).map(|(_, account)| account);
        let restoring = self.restoring.take_if(|(target, _)| *target == key).map(|(_, username)| username);
        match result {
            Ok(session) => {
                let mut tasks = Vec::new();
                if let Some(account) = switch {
                    tasks.push(self.account_switched(account, Ok(session)));
                } else if current {
                    tasks.push(self.keep_session(session));
                    if restoring.is_some() {
                        info!("Restored the Microsoft sign-in");
                        tasks.push(self.appearance_task());
                    }
                } else {
                    tasks.push(self.keep_other_session(session));
                }
                for (id, serial, quick_play) in waiting {
                    // A launch stopped while it waited is not started.
                    if self.games.is_preparing_with(&id, serial) {
                        tasks.push(self.begin_launch(&id, serial, quick_play));
                    }
                }
                // A skin or cape change waits for the selected account's refresh, and goes ahead with the new session.
                if primary {
                    tasks.push(self.resume_profile_change(current));
                }
                Task::batch(tasks)
            }
            Err(error) => {
                warn!("Refreshing the Microsoft session of {key} failed: {}", error.message);
                let mut tasks = Vec::new();
                let mut failed = false;
                for (id, serial, _) in waiting {
                    failed |= self.games.finish_preparing(&id, serial);
                }
                if failed {
                    tasks.push(
                        self.alerts
                            .show(Alert::error(lang::t_with("launch.failed", &[("error", error.message.as_str())])))
                            .discard(),
                    );
                }
                let mut alerted = failed;
                if let Some(account) = switch {
                    tasks.push(self.account_switched(account, Err(error.message.clone())));
                    alerted = true;
                }
                if primary && self.waiting_change.take().is_some() {
                    tasks.push(self.alerts.show(Alert::warn(lang::t("skins.sign_in_again"))).discard());
                    alerted = true;
                }
                if let Some(username) = restoring
                    && current
                {
                    tasks.push(self.restore_failed(username, error, alerted));
                }
                Task::batch(tasks)
            }
        }
    }

    /// Whether the selected account is a Microsoft session holding `token` as its refresh token.
    fn signed_in_with_refresh_token(&self, token: &str) -> bool {
        matches!(&self.account, Some(Account::Microsoft { session }) if session.refresh_token.as_deref() == Some(token))
    }

    /// Keeps a session of the selected account that a refresh produced, and the refresh token it carries, so the next launch
    /// and the next start of the launcher use them.
    fn keep_session(&mut self, session: Session) -> Task<LodestoneAppMessage> {
        let save = match &session.refresh_token {
            Some(refresh_token) => {
                self.credentials.add_and_make_primary(StoredAccount::Microsoft(StoredMicrosoft {
                    refresh_token: refresh_token.clone(),
                    username: session.profile.name.clone(),
                    uuid: Some(session.profile.id.clone()),
                }));
                self.save_credentials()
            }
            None => Task::none(),
        };
        self.account = Some(Account::Microsoft { session });
        save
    }

    /// Keeps a session of an account that is not selected, and the refresh token it carries, without selecting it. An
    /// account signed out while its refresh ran keeps nothing.
    fn keep_other_session(&mut self, session: Session) -> Task<LodestoneAppMessage> {
        let profile = &session.profile;
        let kept = match &session.refresh_token {
            Some(token) => self.credentials.replace_refresh_token(&profile.id, &profile.name, token.clone()),
            None => self
                .credentials
                .accounts
                .iter()
                .any(|account| matches!(account, StoredAccount::Microsoft(microsoft) if microsoft.key() == prepare::session_key(&session))),
        };
        if !kept {
            info!("{} was signed out while its session refreshed, so the session is not kept", profile.name);
            return Task::none();
        }
        let save = if session.refresh_token.is_some() {
            self.save_credentials()
        } else {
            Task::none()
        };
        self.sessions.insert(prepare::session_key(&session), session);
        save
    }

    /// Keeps the selected account's Microsoft session in `sessions` as another account is selected, so a pinned instance
    /// can still play on it. An account that is no longer kept leaves nothing behind.
    pub(super) fn retire_primary(&mut self) {
        let Some(Account::Microsoft { session }) = self.account.take() else {
            return;
        };
        let key = prepare::session_key(&session);
        let kept = self
            .credentials
            .accounts
            .iter()
            .any(|account| matches!(account, StoredAccount::Microsoft(microsoft) if microsoft.key() == key));
        if kept {
            self.sessions.insert(key, session);
        }
    }

    /// The fresh session kept for the account `key`, taken out of `sessions`, when there is one.
    pub(super) fn take_fresh_session(&mut self, key: &str) -> Option<Session> {
        let account = Account::Microsoft {
            session: self.sessions.get(key)?.clone(),
        };
        if prepare::session_check(&account, prepare::unix_now()) != SessionCheck::Fresh {
            return None;
        }
        self.sessions.remove(key)
    }
}
