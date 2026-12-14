//! Launcher sign-in by device code, and the session a refresh hands back.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::Redacted;
use super::account::User;

/// The installation a device sign-in starts for, as the account's device list will name it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    /// 1 to 64 characters, such as the computer's name.
    pub name: String,
    /// 1 to 32 characters, such as `windows`.
    pub os: String,
    /// 1 to 32 characters: the launcher's version.
    pub app_version: String,
}

/// A started device sign-in. The person opens [`DeviceCode::verification_uri_complete`] (or the plain address and types
/// [`DeviceCode::user_code`]) while the launcher polls with [`DeviceCode::device_code`].
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceCode {
    /// The secret the launcher polls with. It is returned once.
    pub device_code: String,
    /// The code the person sees, as `XXXX-XXXX`.
    pub user_code: String,
    pub verification_uri: String,
    /// The same address with the code filled in.
    pub verification_uri_complete: String,
    /// Seconds until the codes expire.
    pub expires_in: u64,
    /// The fewest seconds between two polls.
    pub interval: u64,
}

impl fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceCode")
            .field("device_code", &Redacted(&self.device_code))
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("verification_uri_complete", &self.verification_uri_complete)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish()
    }
}

/// A signed-in launcher session: a short-lived access token and the refresh token that rotates it. A refresh answers one
/// with a new refresh token; the old one is spent.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct Session {
    /// The bearer token for authenticated calls.
    pub access_token: String,
    /// Always `Bearer`.
    pub token_type: String,
    /// Seconds the access token lasts.
    pub expires_in: u64,
    /// The token the next refresh spends.
    pub refresh_token: String,
    pub user: User,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("access_token", &Redacted(&self.access_token))
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("refresh_token", &Redacted(&self.refresh_token))
            .field("user", &self.user)
            .finish()
    }
}

/// An approved device sign-in: the first session, and the device the approval created.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeviceGrant {
    #[serde(flatten)]
    pub session: Session,
    pub device: GrantedDevice,
}

/// The device an approval created. Its id is the one the sync routes take as `device_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedDevice {
    pub id: u64,
    pub name: String,
}

#[cfg(test)]
#[path = "../../tests/model/auth.rs"]
mod tests;
