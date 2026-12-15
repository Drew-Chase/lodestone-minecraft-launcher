//! The HTTP side: one method per route, each sending JSON and reading the answer into its model.

mod requests;

use reqwest::header::{AUTHORIZATION, HeaderName};
use reqwest::{Method, RequestBuilder};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::error::Error;
use crate::model::{
    ActiveSession, BeginUpload, DeviceCode, DeviceGrant, DeviceInfo, Devices, Instance, Session, Storage, UploadSession, UploadUrls, User,
    VersionDetail, VersionSummary,
};

/// The header that tells the refresh and logout routes the token is in the body.
const CLIENT_HEADER: HeaderName = HeaderName::from_static("x-lodestone-client");
/// What the launcher sends in [`CLIENT_HEADER`].
const LAUNCHER: &str = "launcher";

/// A client for one API address. It is cheap to clone and holds no tokens.
#[derive(Debug, Clone)]
pub struct Client {
    http: reqwest::Client,
    base_url: String,
}

impl Client {
    /// A client for the API at `base_url` (such as [`crate::default_base_url`]), naming itself `user_agent`. It is built from
    /// the launcher's network settings, so a proxy chosen in Settings applies.
    pub fn new(base_url: impl Into<String>, user_agent: &str) -> Self {
        let http = lodestone_net::builder()
            .user_agent(user_agent)
            .build()
            .unwrap_or_else(|_| lodestone_net::client());
        let base_url = base_url.into().trim_end_matches('/').to_owned();
        Self { http, base_url }
    }

    /// The API address, without a trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    // Device sign-in and the launcher's session.

    /// Starts a device sign-in for this installation.
    pub async fn device_start(&self, device: &DeviceInfo) -> Result<DeviceCode, Error> {
        self.json(self.request(Method::POST, "/device/start", None).json(device)).await
    }

    /// Polls a device sign-in. Until it is approved this fails with `authorization_pending`, `slow_down` (with a
    /// `Retry-After`), `access_denied` or `expired_token`.
    pub async fn device_token(&self, device_code: &str) -> Result<DeviceGrant, Error> {
        let body = json!({ "device_code": device_code });
        self.json(self.request(Method::POST, "/device/token", None).json(&body)).await
    }

    /// Spends `refresh_token` for a new session. The answer carries the next refresh token; the one sent is used up.
    pub async fn refresh(&self, refresh_token: &str) -> Result<Session, Error> {
        let body = json!({ "refresh_token": refresh_token });
        self.json(self.launcher_request("/auth/refresh").json(&body)).await
    }

    /// Ends the session `refresh_token` belongs to.
    pub async fn logout(&self, refresh_token: &str) -> Result<(), Error> {
        let body = json!({ "refresh_token": refresh_token });
        self.empty(self.launcher_request("/auth/logout").json(&body)).await
    }

    // The account.

    /// The signed-in account.
    pub async fn me(&self, access_token: &str) -> Result<User, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            user: User,
        }
        let answer: Answer = self.json(self.request(Method::GET, "/me", Some(access_token))).await?;
        Ok(answer.user)
    }

    /// The account's active devices and the plan's allowance.
    pub async fn devices(&self, access_token: &str) -> Result<Devices, Error> {
        self.json(self.request(Method::GET, "/devices", Some(access_token))).await
    }

    /// Revokes a device and every session issued to it.
    pub async fn revoke_device(&self, access_token: &str, device_id: u64) -> Result<(), Error> {
        let path = format!("/devices/{device_id}");
        self.empty(self.request(Method::DELETE, &path, Some(access_token))).await
    }

    /// The account's active sessions.
    pub async fn sessions(&self, access_token: &str) -> Result<Vec<ActiveSession>, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            sessions: Vec<ActiveSession>,
        }
        let answer: Answer = self.json(self.request(Method::GET, "/account/sessions", Some(access_token))).await?;
        Ok(answer.sessions)
    }

    /// Revokes another session of the account. The caller's own fails with `cannot_revoke_current`; use [`Client::logout`].
    pub async fn revoke_session(&self, access_token: &str, session_id: &str) -> Result<(), Error> {
        let path = format!("/account/sessions/{}", segment(session_id));
        self.empty(self.request(Method::DELETE, &path, Some(access_token))).await
    }

    /// Revokes every session but the caller's, and returns how many were revoked.
    pub async fn revoke_other_sessions(&self, access_token: &str) -> Result<u64, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            count: u64,
        }
        let request = self.request(Method::POST, "/account/sessions/revoke-others", Some(access_token));
        let answer: Answer = self.json(request).await?;
        Ok(answer.count)
    }

    /// Sets the account's username, and returns it as stored.
    pub async fn set_username(&self, access_token: &str, username: &str) -> Result<String, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            username: String,
        }
        let body = json!({ "username": username });
        let answer: Answer = self
            .json(self.request(Method::POST, "/account/username", Some(access_token)).json(&body))
            .await?;
        Ok(answer.username)
    }

    // Storage and sync.

    /// How much the account stores, and what its plan allows.
    pub async fn storage(&self, access_token: &str) -> Result<Storage, Error> {
        self.json(self.request(Method::GET, "/storage", Some(access_token))).await
    }

    /// The instances the caller owns, and those shared with the caller.
    pub async fn instances(&self, access_token: &str) -> Result<Vec<Instance>, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            instances: Vec<Instance>,
        }
        let answer: Answer = self.json(self.request(Method::GET, "/instances", Some(access_token))).await?;
        Ok(answer.instances)
    }

    /// Creates a synced instance named `name`, owned by the caller.
    pub async fn create_instance(&self, access_token: &str, name: &str) -> Result<Instance, Error> {
        let body = json!({ "name": name });
        let request = self.request(Method::POST, "/instances", Some(access_token)).json(&body);
        Ok(self.json::<InstanceAnswer>(request).await?.instance)
    }

    /// One instance the caller may read.
    pub async fn instance(&self, access_token: &str, instance_id: u64) -> Result<Instance, Error> {
        let path = format!("/instances/{instance_id}");
        Ok(self
            .json::<InstanceAnswer>(self.request(Method::GET, &path, Some(access_token)))
            .await?
            .instance)
    }

    /// Deletes an instance the caller owns, with its versions.
    pub async fn delete_instance(&self, access_token: &str, instance_id: u64) -> Result<(), Error> {
        let path = format!("/instances/{instance_id}");
        self.empty(self.request(Method::DELETE, &path, Some(access_token))).await
    }

    /// Begins an upload of a new version. PUT each of the answer's blobs, then [`Client::commit_upload`].
    pub async fn begin_upload(&self, access_token: &str, instance_id: u64, upload: &BeginUpload) -> Result<UploadSession, Error> {
        let path = format!("/instances/{instance_id}/uploads");
        self.json(self.request(Method::POST, &path, Some(access_token)).json(upload)).await
    }

    /// Commits an upload and returns the version it wrote. A blob not yet stored fails with `upload_incomplete`, its SHA-256
    /// in [`Error::Api`]'s `missing`, and the upload stays open for another PUT.
    pub async fn commit_upload(&self, access_token: &str, instance_id: u64, upload_id: &str) -> Result<VersionSummary, Error> {
        let path = format!("/instances/{instance_id}/uploads/{}/commit", segment(upload_id));
        Ok(self
            .json::<VersionAnswer>(self.request(Method::POST, &path, Some(access_token)))
            .await?
            .version)
    }

    /// Fresh presigned PUTs for the blobs an open upload has not yet stored, for when its URLs run out before the upload
    /// is done. They carry the same session tag, so the blobs already sent still count at the commit.
    pub async fn refresh_upload_urls(&self, access_token: &str, instance_id: u64, upload_id: &str) -> Result<UploadUrls, Error> {
        let path = format!("/instances/{instance_id}/uploads/{}/urls", segment(upload_id));
        self.json(self.request(Method::POST, &path, Some(access_token))).await
    }

    /// The instance's versions, newest first, at most 100.
    pub async fn versions(&self, access_token: &str, instance_id: u64) -> Result<Vec<VersionSummary>, Error> {
        #[derive(serde::Deserialize)]
        struct Answer {
            versions: Vec<VersionSummary>,
        }
        let path = format!("/instances/{instance_id}/versions");
        let answer: Answer = self.json(self.request(Method::GET, &path, Some(access_token))).await?;
        Ok(answer.versions)
    }

    /// The instance's latest version with its files. An instance with no version yet fails with `not_found`.
    pub async fn latest_version(&self, access_token: &str, instance_id: u64) -> Result<VersionDetail, Error> {
        let path = format!("/instances/{instance_id}/versions/latest");
        self.json(self.request(Method::GET, &path, Some(access_token))).await
    }

    /// One version of the instance with its files.
    pub async fn version(&self, access_token: &str, instance_id: u64, version_id: u64) -> Result<VersionDetail, Error> {
        let path = format!("/instances/{instance_id}/versions/{version_id}");
        self.json(self.request(Method::GET, &path, Some(access_token))).await
    }

    // The plumbing.

    /// A request to `path` under the base address, with the bearer token when one is given.
    fn request(&self, method: Method, path: &str, access_token: Option<&str>) -> RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.base_url));
        match access_token {
            Some(token) => request.header(AUTHORIZATION, format!("Bearer {token}")),
            None => request,
        }
    }

    /// A POST to a route that takes the launcher's refresh token in the body.
    fn launcher_request(&self, path: &str) -> RequestBuilder {
        self.request(Method::POST, path, None).header(CLIENT_HEADER, LAUNCHER)
    }

    /// Sends `request` and reads a successful answer as `T`.
    async fn json<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T, Error> {
        let body = self.send(request).await?;
        Ok(serde_json::from_slice(body.as_ref())?)
    }

    /// Sends `request` and drops a successful answer's body.
    async fn empty(&self, request: RequestBuilder) -> Result<(), Error> {
        self.send(request).await.map(drop)
    }

    /// Sends `request` and returns a successful answer's body. Any other answer is [`Error::Api`].
    async fn send(&self, request: RequestBuilder) -> Result<impl AsRef<[u8]>, Error> {
        let response = request.send().await?;
        let status = response.status();
        let path = response.url().path().to_owned();
        let headers = response.headers().clone();
        let body = response.bytes().await?;
        if status.is_success() {
            return Ok(body);
        }
        let error = Error::from_answer(status.as_u16(), &headers, &body);
        if let Some(code) = error.code() {
            tracing::debug!("the Lodestone API answered {path} with {status}: {code}");
        }
        Err(error)
    }
}

#[derive(serde::Deserialize)]
struct InstanceAnswer {
    instance: Instance,
}

#[derive(serde::Deserialize)]
struct VersionAnswer {
    version: VersionSummary,
}

/// `value` as one path segment: anything but letters, digits and `-_~` is percent-encoded, so an id never adds or climbs a segment.
pub(crate) fn segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
#[path = "../tests/client.rs"]
mod tests;
