//! A client for the Lodestone website's API: launcher sign-in by device code, the account's devices and sessions, and the
//! storage and sync routes that keep an instance's files and its version history online.
//!
//! The API answers JSON. A failure is `{"error": "<code>"}` with an HTTP status, which comes back as [`Error::Api`] with the
//! code read into an [`ErrorCode`]. The caller holds the tokens and passes the access token to each call that needs one;
//! nothing here stores them.
//!
//! This crate has no GUI code.

mod client;
mod device;
mod error;
pub mod model;

pub use client::Client;
pub use device::{DevicePoll, MIN_INTERVAL, SLOW_DOWN_STEP};
pub use error::{Error, ErrorCode};

/// The API's address when the build names none: the local website in a debug build, the public site in a release build.
const DEBUG_BASE_URL: &str = "http://localhost:8000/api";
const RELEASE_BASE_URL: &str = "https://lodestonelauncher.com/api";

/// The address the launcher talks to. `LODESTONE_API_URL` at build time wins when it is set and not blank; otherwise a debug
/// build uses the local website and a release build the public one.
pub fn default_base_url() -> &'static str {
    match option_env!("LODESTONE_API_URL").map(str::trim) {
        Some(url) if !url.is_empty() => url,
        _ if cfg!(debug_assertions) => DEBUG_BASE_URL,
        _ => RELEASE_BASE_URL,
    }
}

#[cfg(test)]
#[path = "../tests/lib.rs"]
mod tests;
