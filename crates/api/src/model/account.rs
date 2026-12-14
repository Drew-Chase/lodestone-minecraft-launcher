//! The account: its user record, its launcher devices and its signed-in sessions.

use serde::{Deserialize, Serialize};

/// The signed-in account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: u64,
    pub email: String,
    pub email_verified: bool,
    pub display_name: Option<String>,
    /// Chosen after sign-up, so a new account has none.
    pub username: Option<String>,
    #[serde(default)]
    pub presence_hidden: bool,
    pub created_at: String,
}

/// One launcher installation that may sign in to the account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Device {
    pub id: u64,
    pub name: String,
    pub os: String,
    pub app_version: String,
    pub created_at: String,
    /// When the device last refreshed its session. `None` before its first refresh.
    pub last_seen_at: Option<String>,
}

/// The account's active devices, newest first, and how many the plan allows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Devices {
    pub devices: Vec<Device>,
    /// The plan's device allowance. `None` is unlimited.
    pub limit: Option<u32>,
}

/// One active session of the account: a sign-in and every token rotated from it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ActiveSession {
    /// The session family's id, which [`crate::Client::revoke_session`] takes.
    pub id: String,
    /// `web` or `launcher`.
    pub client: String,
    pub created_at: String,
    pub last_used_at: String,
    /// Whether this is the session of the access token that asked.
    pub current: bool,
}

#[cfg(test)]
#[path = "../../tests/model/account.rs"]
mod tests;
