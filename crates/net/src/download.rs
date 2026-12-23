//! Downloading one file so that a broken download never looks finished.
//!
//! The answer must be a success, the bytes stream into a part file beside the target, the SHA-1, the SHA-256 and the size
//! are checked while they stream, and only a file that passed every check is renamed into place. A failed or abandoned download
//! removes its part file, so the target is either the old file, the new file, or absent.
//!
//! A download that fails for a reason that may pass (the connection, a timeout, a busy server) is tried again, since one
//! such failure among the thousands of files of a modpack would otherwise end the whole install.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha1::{Digest, Sha1};
use sha2::Sha256;
use tokio::io::AsyncWriteExt;

/// One file to download: where from, where to, and what it must match. A `None` check is skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub url: String,
    pub path: PathBuf,
    /// The SHA-1 the file must hash to, as hex in either case.
    pub sha1: Option<String>,
    /// The SHA-256 the file must hash to, as hex in either case.
    pub sha256: Option<String>,
    /// The size in bytes the file must have.
    pub size: Option<u64>,
}

impl Target {
    /// A target with no hash or size to check.
    pub fn unchecked(url: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            path: path.into(),
            sha1: None,
            sha256: None,
            size: None,
        }
    }

    /// This target with the SHA-256 it must hash to.
    pub fn with_sha256(mut self, sha256: impl Into<String>) -> Self {
        self.sha256 = Some(sha256.into());
        self
    }
}

/// Why a download failed.
#[derive(Debug)]
pub enum Error {
    /// The request could not be sent, or the body stopped arriving.
    Request { url: String, source: reqwest::Error },
    /// The server answered with something other than a success.
    Status { url: String, status: u16 },
    /// The part file or the target could not be written.
    Io { path: PathBuf, source: std::io::Error },
    /// The body was not the size the target expects.
    Size { url: String, expected: u64, received: u64 },
    /// The body did not hash to the SHA-1 the target expects.
    Sha1 { url: String, expected: String, received: String },
    /// The body did not hash to the SHA-256 the target expects.
    Sha256 { url: String, expected: String, received: String },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Request { url, source } => write!(f, "could not download {url}: {source}"),
            Error::Status { url, status } => write!(f, "{url} answered with HTTP status {status}"),
            Error::Io { path, source } => write!(f, "could not write {}: {source}", path.display()),
            Error::Size { url, expected, received } => {
                write!(f, "{url} sent {received} bytes, but {expected} were expected")
            }
            Error::Sha1 { url, expected, received } => {
                write!(f, "{url} does not match its SHA-1 (expected {expected}, got {received})")
            }
            Error::Sha256 { url, expected, received } => {
                write!(f, "{url} does not match its SHA-256 (expected {expected}, got {received})")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Request { source, .. } => Some(source),
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// How many times a download that failed for a passing reason is tried again.
const RETRIES: u32 = 2;
/// How long the first retry waits. Each later one waits this much longer.
const RETRY_WAIT: Duration = Duration::from_millis(400);

impl Error {
    /// Whether the same download may succeed if it is tried again: the request or the body failed on the way, or the server
    /// said it was busy. A missing file, a refusal and a file that fails its checks are not.
    pub fn is_transient(&self) -> bool {
        match self {
            Error::Request { source, .. } => !source.is_builder() && !source.is_redirect(),
            Error::Status { status, .. } => matches!(status, 408 | 425 | 429 | 500 | 502 | 503 | 504),
            _ => false,
        }
    }
}

/// Downloads `target` with `client`, and returns the number of bytes written. `progress` is called after each chunk with
/// the bytes received so far and the total, when the target or the server names one. Every byte also counts towards
/// [`crate::bytes_received`].
///
/// A download that fails for a passing reason ([`Error::is_transient`]) starts again, up to [`RETRIES`] times. The bytes
/// `progress` is given never go down: a retry reports again only once it is past what the failed attempt received.
pub async fn fetch(client: &reqwest::Client, target: &Target, mut progress: impl FnMut(u64, Option<u64>)) -> Result<u64, Error> {
    let mut reported = 0u64;
    let mut attempt = 0;
    loop {
        let tried = fetch_once(client, target, |received, total| {
            if received > reported {
                reported = received;
                progress(received, total);
            }
        })
        .await;
        match tried {
            Err(error) if attempt < RETRIES && error.is_transient() => {
                attempt += 1;
                tracing::debug!("retrying a download that failed ({attempt} of {RETRIES}): {error}");
                tokio::time::sleep(RETRY_WAIT * attempt).await;
            }
            done => return done,
        }
    }
}

/// One attempt at downloading `target`.
async fn fetch_once(client: &reqwest::Client, target: &Target, mut progress: impl FnMut(u64, Option<u64>)) -> Result<u64, Error> {
    let url = target.url.as_str();
    let failed = |source| Error::Request {
        url: url.to_string(),
        source,
    };
    let mut get = client.get(url);
    if let Some(agent) = agent_for(url) {
        get = get.header(reqwest::header::USER_AGENT, agent);
    }
    let mut response = get.send().await.map_err(failed)?;
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Status {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    if let (Some(expected), Some(announced)) = (target.size, response.content_length())
        && expected != announced
    {
        return Err(Error::Size {
            url: url.to_string(),
            expected,
            received: announced,
        });
    }
    let total = target.size.or_else(|| response.content_length());

    if let Some(parent) = target.path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|source| Error::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let part = PartFile::beside(&target.path);
    let io = |source| Error::Io {
        path: part.path.clone(),
        source,
    };
    let mut file = tokio::fs::File::create(&part.path).await.map_err(io)?;
    let mut hasher = target.sha1.as_ref().map(|_| Sha1::new());
    let mut sha256 = target.sha256.as_ref().map(|_| Sha256::new());
    let mut received: u64 = 0;
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        received += chunk.len() as u64;
        if let Some(expected) = target.size
            && received > expected
        {
            return Err(Error::Size {
                url: url.to_string(),
                expected,
                received,
            });
        }
        if let Some(hasher) = hasher.as_mut() {
            hasher.update(&chunk);
        }
        if let Some(sha256) = sha256.as_mut() {
            sha256.update(&chunk);
        }
        file.write_all(&chunk).await.map_err(io)?;
        crate::record_bytes(chunk.len() as u64);
        progress(received, total);
    }
    file.flush().await.map_err(io)?;
    file.sync_all().await.map_err(io)?;
    drop(file);

    if let Some(expected) = target.size
        && received != expected
    {
        return Err(Error::Size {
            url: url.to_string(),
            expected,
            received,
        });
    }
    if let (Some(expected), Some(hasher)) = (target.sha1.as_deref(), hasher) {
        let digest = hex(&hasher.finalize());
        if !digest.eq_ignore_ascii_case(expected) {
            return Err(Error::Sha1 {
                url: url.to_string(),
                expected: expected.to_string(),
                received: digest,
            });
        }
    }
    if let (Some(expected), Some(sha256)) = (target.sha256.as_deref(), sha256) {
        let digest = hex(&sha256.finalize());
        if !digest.eq_ignore_ascii_case(expected) {
            return Err(Error::Sha256 {
                url: url.to_string(),
                expected: expected.to_string(),
                received: digest,
            });
        }
    }
    part.finish(&target.path).await?;
    Ok(received)
}

/// The user agent CurseForge's file CDN accepts. It turns away the client's own agent, so its downloads present as Firefox.
const BROWSER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:128.0) Gecko/20100101 Firefox/128.0";

/// The user agent a download from `url` presents: a browser's for a CurseForge CDN host, and the client's own otherwise.
fn agent_for(url: &str) -> Option<&'static str> {
    let host = reqwest::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
    (host == "forgecdn.net" || host.ends_with(".forgecdn.net")).then_some(BROWSER_AGENT)
}

/// The SHA-1 of the file at `path`, as lowercase hex.
pub fn sha1_of_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex(&hasher.finalize()))
}

/// The SHA-1 of `bytes`, as lowercase hex.
pub fn sha1_hex(bytes: &[u8]) -> String {
    hex(&Sha1::digest(bytes))
}

/// The SHA-256 of the file at `path`, as lowercase hex.
pub fn sha256_of_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex(&hasher.finalize()))
}

/// The SHA-256 of `bytes`, as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Lowercase hex of `bytes`.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// A part file beside a target. Each download gets its own name, so two downloads of one target never write the same
/// part file. It is removed when dropped unless it was renamed into place.
struct PartFile {
    path: PathBuf,
    finished: bool,
}

impl PartFile {
    fn beside(target: &Path) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = target.file_name().map_or_else(|| "download".into(), |name| name.to_string_lossy());
        let path = target.with_file_name(format!(".{name}.{}-{serial}.part", std::process::id()));
        Self { path, finished: false }
    }

    /// Renames the part file over `target`.
    async fn finish(mut self, target: &Path) -> Result<(), Error> {
        tokio::fs::rename(&self.path, target).await.map_err(|source| Error::Io {
            path: target.to_path_buf(),
            source,
        })?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
#[path = "../tests/download.rs"]
mod tests;
