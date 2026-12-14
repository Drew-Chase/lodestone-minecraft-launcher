//! The Lodestone session in the OS keyring: Credential Manager on Windows, the Keychain on macOS, and the Secret Service
//! on Linux. One entry holds the refresh token with the account and the device it belongs to, so a launcher that starts
//! again shows the account at once and refreshes in the background.
//!
//! The entry's user name is made from the config folder, so a development run, a portable launcher and the installed
//! launcher each keep their own sign-in. Every call here blocks, so it runs only on tokio's blocking pool.

use std::fmt;
use std::path::Path;

use lodestone_api::model::{GrantedDevice, User};
use serde::{Deserialize, Serialize};

use crate::app::paths;

/// The service every entry is filed under.
pub const SERVICE: &str = "Lodestone Launcher";

/// What the keyring keeps: the token the next refresh spends, the account, and this computer's device.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub refresh_token: String,
    pub user: User,
    pub device: GrantedDevice,
}

impl fmt::Debug for Stored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stored")
            .field("refresh_token", &"<redacted>")
            .field("user", &self.user.id)
            .field("device", &self.device.id)
            .finish()
    }
}

/// Why the keyring could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyringError {
    /// There is no keyring to use: no Secret Service is running, or the keychain refused. The sign-in then lasts until the
    /// launcher closes.
    Unavailable(String),
    /// The entry exists but does not hold a session this launcher can read. It is treated as signed out.
    Unreadable(String),
}

impl fmt::Display for KeyringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyringError::Unavailable(error) => write!(f, "the keyring is unavailable: {error}"),
            KeyringError::Unreadable(error) => write!(f, "the keyring entry is unreadable: {error}"),
        }
    }
}

/// The entry's user name for the config folder `config`: `session:` and a stable hash of its path.
pub fn user_for(config: &Path) -> String {
    format!("session:{:016x}", fnv1a(config.to_string_lossy().as_bytes()))
}

/// FNV-1a, 64 bits: the same for a path on every run and every build, unlike the standard library's hasher.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// `stored` as the entry's text.
pub fn encode(stored: &Stored) -> String {
    serde_json::to_string(stored).expect("a stored session always serialises")
}

/// The entry's text as a session.
pub fn decode(text: &str) -> Result<Stored, KeyringError> {
    serde_json::from_str(text).map_err(|error| KeyringError::Unreadable(error.to_string()))
}

/// This launcher's entry.
fn entry() -> Result<keyring::Entry, KeyringError> {
    let config = paths::config_dir().ok_or_else(|| KeyringError::Unavailable("no config folder".to_owned()))?;
    keyring::Entry::new(SERVICE, &user_for(&config)).map_err(unavailable)
}

fn unavailable(error: keyring::Error) -> KeyringError {
    KeyringError::Unavailable(error.to_string())
}

/// The session kept by an earlier run, or `None` when there is none.
pub fn load() -> Result<Option<Stored>, KeyringError> {
    match entry()?.get_password() {
        Ok(text) => decode(&text).map(Some),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(unavailable(error)),
    }
}

/// Keeps `stored`, replacing what the entry held.
pub fn store(stored: &Stored) -> Result<(), KeyringError> {
    entry()?.set_password(&encode(stored)).map_err(unavailable)
}

/// Removes the entry. An entry that is already gone is not an error.
pub fn delete() -> Result<(), KeyringError> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(unavailable(error)),
    }
}

#[cfg(test)]
#[path = "../../../tests/app/lodestone_account/keyring.rs"]
mod tests;
