//! Uploading one file to a presigned address, such as a Cloudflare R2 PUT.
//!
//! The file streams from disk as the body, so a large file is never held in memory. The request carries exactly the
//! headers the signer named, since a presigned PUT fails when a signed header is missing or differs, and a fixed
//! `Content-Length`, so the body is never sent chunked. Uploads do not count towards [`crate::bytes_received`].

use std::fmt;
use std::path::{Path, PathBuf};

use futures_util::stream;
use tokio::io::AsyncReadExt;

/// How many bytes are read from the file for each piece of the body.
const CHUNK: usize = 64 * 1024;

/// Why an upload failed.
#[derive(Debug)]
pub enum Error {
    /// The request could not be sent, a header could not be used, or the body stopped being read.
    Request { url: String, source: reqwest::Error },
    /// The server answered with something other than a success.
    Status { url: String, status: u16 },
    /// The file could not be opened or measured.
    Io { path: PathBuf, source: std::io::Error },
    /// The file is not the size the upload was signed for.
    Size { path: PathBuf, expected: u64, found: u64 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Request { url, source } => write!(f, "could not upload to {url}: {source}"),
            Error::Status { url, status } => write!(f, "{url} answered the upload with HTTP status {status}"),
            Error::Io { path, source } => write!(f, "could not read {}: {source}", path.display()),
            Error::Size { path, expected, found } => {
                write!(f, "{} is {found} bytes, but the upload expects {expected}", path.display())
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

/// PUTs the file at `path` to `url` with `client`, sending exactly `headers` and a `Content-Length` of `size`. The file must
/// be `size` bytes long. `progress` is called with the bytes sent so far as the body is read.
pub async fn put_file(
    client: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    path: &Path,
    size: u64,
    mut progress: impl FnMut(u64),
) -> Result<(), Error> {
    let io = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let file = tokio::fs::File::open(path).await.map_err(io)?;
    let found = file.metadata().await.map_err(io)?.len();
    if found != size {
        return Err(Error::Size {
            path: path.to_path_buf(),
            expected: size,
            found,
        });
    }

    // The body reports what it has read through a channel, so `progress` runs on this task and need not be `Send` or
    // `'static`.
    let (sent_tx, mut sent_rx) = tokio::sync::mpsc::unbounded_channel::<u64>();
    let body = reqwest::Body::wrap_stream(body_stream(file, size, sent_tx));

    let mut request = client.put(url);
    for (name, value) in headers {
        // A signed Content-Length is the same number as `size`, so the one set below stands for it.
        if name.eq_ignore_ascii_case(reqwest::header::CONTENT_LENGTH.as_str()) {
            continue;
        }
        request = request.header(name.as_str(), value.as_str());
    }
    let send = request.header(reqwest::header::CONTENT_LENGTH, size).body(body).send();
    tokio::pin!(send);

    let response = loop {
        tokio::select! {
            biased;
            Some(sent) = sent_rx.recv() => progress(sent),
            response = &mut send => break response,
        }
    };
    while let Ok(sent) = sent_rx.try_recv() {
        progress(sent);
    }

    let response = response.map_err(|source| Error::Request {
        url: url.to_string(),
        source,
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Status {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    Ok(())
}

/// The file's bytes as a stream of pieces, `size` bytes in all. A file that ends early is an error, so the body never
/// falls short of the length the request announced. Each piece reports the running total on `sent`.
fn body_stream(
    file: tokio::fs::File,
    size: u64,
    sent: tokio::sync::mpsc::UnboundedSender<u64>,
) -> impl futures_util::Stream<Item = std::io::Result<Vec<u8>>> + Send + 'static {
    stream::try_unfold((file, 0u64, sent), move |(mut file, read, sent)| async move {
        let remaining = size - read;
        if remaining == 0 {
            return Ok(None);
        }
        let mut piece = vec![0u8; remaining.min(CHUNK as u64) as usize];
        let count = file.read(&mut piece).await?;
        if count == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                format!("the file ended after {read} of {size} bytes"),
            ));
        }
        piece.truncate(count);
        let read = read + count as u64;
        let _ = sent.send(read);
        Ok(Some((piece, (file, read, sent))))
    })
}

#[cfg(test)]
#[path = "../tests/upload.rs"]
mod tests;
