//! Why a call failed, and the error codes the API answers with.

use std::fmt;
use std::time::Duration;

use reqwest::header::{HeaderMap, RETRY_AFTER};

/// Writes [`ErrorCode`] from one list, so a variant and its code are named once and [`ErrorCode::from_code`] and
/// [`ErrorCode::as_str`] cannot disagree.
macro_rules! error_codes {
    ($($(#[$doc:meta])* $variant:ident = $code:literal,)*) => {
        /// A code the API answers a failure with, as in the "Error codes" table of `website/api/README.md`. A code this
        /// client does not know yet is kept as it came, in [`ErrorCode::Unknown`].
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub enum ErrorCode {
            $($(#[$doc])* $variant,)*
            /// A code this client does not know, or an empty one when the body named none.
            Unknown(String),
        }

        impl ErrorCode {
            /// Every code this client knows, in the order of the list.
            pub const KNOWN: &'static [&'static str] = &[$($code),*];

            /// The code for `code`, or [`ErrorCode::Unknown`] when it is not one this client knows.
            pub fn from_code(code: &str) -> Self {
                match code {
                    $($code => Self::$variant,)*
                    other => Self::Unknown(other.to_owned()),
                }
            }

            /// The code as the API writes it.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $code,)*
                    Self::Unknown(code) => code,
                }
            }
        }
    };
}

error_codes! {
    /// The body is not a JSON object.
    InvalidJson = "invalid_json",
    /// A required field is absent or not a string.
    MissingField = "missing_field",
    InvalidEmail = "invalid_email",
    InvalidDisplayName = "invalid_display_name",
    PasswordTooShort = "password_too_short",
    PasswordTooLong = "password_too_long",
    PasswordBreached = "password_breached",
    /// The email token is absent, unknown, already used, or for another purpose.
    InvalidToken = "invalid_token",
    /// The email token is past its expiry.
    TokenExpired = "token_expired",
    InvalidCredentials = "invalid_credentials",
    /// The access token is missing, malformed, expired or forged.
    Unauthorized = "unauthorized",
    /// The refresh token is unknown or revoked, or was used within the last 10 seconds.
    RefreshInvalid = "refresh_invalid",
    /// A refresh token came back after it was used, and its whole session family is revoked.
    RefreshReused = "refresh_reused",
    /// The refresh token passed its idle or total lifetime.
    RefreshExpired = "refresh_expired",
    CannotRevokeCurrent = "cannot_revoke_current",
    ClientHeaderMissing = "client_header_missing",
    NotFound = "not_found",
    MethodNotAllowed = "method_not_allowed",
    HttpError = "http_error",
    /// Too many attempts. `Retry-After` gives the seconds to wait.
    RateLimited = "rate_limited",
    InvalidUsername = "invalid_username",
    UsernameTaken = "username_taken",
    UsernameRequired = "username_required",
    EmailNotVerified = "email_not_verified",
    InvalidDevice = "invalid_device",
    InvalidDeviceCode = "invalid_device_code",
    /// The device code is not approved yet. Poll again.
    AuthorizationPending = "authorization_pending",
    /// Polled too soon. `Retry-After` gives the seconds to wait.
    SlowDown = "slow_down",
    /// The sign-in was denied.
    AccessDenied = "access_denied",
    /// The device code expired while pending, or was already redeemed.
    ExpiredToken = "expired_token",
    InvalidCode = "invalid_code",
    CodeExpired = "code_expired",
    CodeUsed = "code_used",
    DeviceLimitReached = "device_limit_reached",
    InvalidFriend = "invalid_friend",
    AlreadyFriends = "already_friends",
    RequestPending = "request_pending",
    InvalidInvite = "invalid_invite",
    InviteExpired = "invite_expired",
    InviteUsed = "invite_used",
    InvalidPlan = "invalid_plan",
    BillingUnavailable = "billing_unavailable",
    BillingFailed = "billing_failed",
    AlreadySubscribed = "already_subscribed",
    NoBillingAccount = "no_billing_account",
    InvalidSignature = "invalid_signature",
    MinecraftUnavailable = "minecraft_unavailable",
    InvalidName = "invalid_name",
    InvalidManifest = "invalid_manifest",
    InvalidAccess = "invalid_access",
    InvalidShare = "invalid_share",
    Forbidden = "forbidden",
    PlanRequired = "plan_required",
    InstanceFrozen = "instance_frozen",
    VersionIsHead = "version_is_head",
    ReauthRequired = "reauth_required",
    SharingNotAllowed = "sharing_not_allowed",
    StorageUnavailable = "storage_unavailable",
    QuotaExceeded = "quota_exceeded",
    /// A commit found blobs this session has not stored; [`Error::Api`]'s `missing` lists them.
    UploadIncomplete = "upload_incomplete",
    UploadCommitted = "upload_committed",
    ShareLimitReached = "share_limit_reached",
    UploadExpired = "upload_expired",
    InternalError = "internal_error",
    /// The body is larger than the route accepts.
    PayloadTooLarge = "payload_too_large",
    InvalidMinecraftVersion = "invalid_minecraft_version",
    InvalidLoader = "invalid_loader",
    InvalidLoaderVersion = "invalid_loader_version",
    InvalidMessage = "invalid_message",
    InvalidTitle = "invalid_title",
    InvalidDescription = "invalid_description",
    InvalidComment = "invalid_comment",
    InvalidReview = "invalid_review",
    InvalidBaseVersion = "invalid_base_version",
    InvalidStatus = "invalid_status",
    RequestClosed = "request_closed",
    RequestMerged = "request_merged",
    /// The version a change request was made on no longer exists, so it cannot be merged. Update the request.
    StaleBase = "stale_base",
    /// A push named a base that is not the latest version. Pull, then begin again.
    VersionConflict = "version_conflict",
    /// A merge found paths (or the game) changed differently on both sides; [`Error::Api`]'s `paths` and `game` name them.
    MergeConflict = "merge_conflict",
    /// A merge's `resolve` was not `{"files": {path: "head"|"request"}, "game": "head"|"request"}`.
    InvalidResolution = "invalid_resolution",
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a call failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The API answered with a failure.
    #[error("the Lodestone API answered {status}: {code}")]
    Api {
        status: u16,
        code: ErrorCode,
        /// The seconds `Retry-After` asked to wait, sent with `rate_limited` and `slow_down`.
        retry_after: Option<u64>,
        /// The blobs an `upload_incomplete` commit found unstored, by SHA-256. Empty for any other failure.
        missing: Vec<String>,
        /// The paths a `merge_conflict` merge left unresolved, sorted. Empty for any other failure.
        paths: Vec<String>,
        /// Whether a `merge_conflict` merge found the game (Minecraft version, loader and loader version) changed
        /// differently on both sides.
        game: bool,
    },
    /// The API could not be reached, or its answer stopped arriving.
    #[error("the Lodestone API could not be reached: {0}")]
    Network(#[from] reqwest::Error),
    /// A successful answer was not the JSON the call expects.
    #[error("the Lodestone API's answer could not be read: {0}")]
    Body(#[from] serde_json::Error),
}

impl Error {
    /// The API's error code, for a failure the API answered.
    pub fn code(&self) -> Option<&ErrorCode> {
        match self {
            Error::Api { code, .. } => Some(code),
            _ => None,
        }
    }

    /// Whether the tokens no longer work, so the person must sign in again.
    pub fn needs_sign_in(&self) -> bool {
        matches!(
            self.code(),
            Some(
                ErrorCode::RefreshInvalid
                    | ErrorCode::RefreshReused
                    | ErrorCode::RefreshExpired
                    | ErrorCode::InvalidToken
                    | ErrorCode::TokenExpired
                    | ErrorCode::Unauthorized
            )
        )
    }

    /// How long the API asked to wait before trying again.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Error::Api { retry_after, .. } => retry_after.map(Duration::from_secs),
            _ => None,
        }
    }

    /// The failure an answer with `status`, `headers` and `body` stands for. A body that names no code gives an empty
    /// [`ErrorCode::Unknown`], so a proxy's HTML error page still keeps its status.
    pub(crate) fn from_answer(status: u16, headers: &HeaderMap, body: &[u8]) -> Self {
        #[derive(serde::Deserialize)]
        struct Body {
            #[serde(default)]
            error: Option<String>,
            #[serde(default)]
            missing: Vec<String>,
            #[serde(default)]
            paths: Vec<String>,
            #[serde(default)]
            game: bool,
        }
        let body = serde_json::from_slice::<Body>(body).unwrap_or(Body {
            error: None,
            missing: Vec::new(),
            paths: Vec::new(),
            game: false,
        });
        Error::Api {
            status,
            code: ErrorCode::from_code(&body.error.unwrap_or_default()),
            retry_after: retry_after(headers),
            missing: body.missing,
            paths: body.paths,
            game: body.game,
        }
    }
}

/// The seconds a `Retry-After` header asks to wait. The API sends seconds only, so the date form is not read.
pub(crate) fn retry_after(headers: &HeaderMap) -> Option<u64> {
    headers.get(RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()
}

#[cfg(test)]
#[path = "../tests/error.rs"]
mod tests;
