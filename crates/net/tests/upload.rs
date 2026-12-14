use std::path::PathBuf;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use super::*;

/// One request as the server read it: the head as text, with the header names as sent, and the body bytes.
struct Captured {
    head: String,
    body: Vec<u8>,
}

impl Captured {
    /// The value of header `name`, matched without regard to case.
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }
}

/// An HTTP server that reads each whole request (its head, then a `Content-Length` body), hands it to the returned receiver,
/// and answers with `status`. Returns its address and the receiver.
async fn serve(status: &'static str) -> (String, mpsc::UnboundedReceiver<Captured>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut raw = Vec::new();
            let mut buffer = [0u8; 4096];
            let head_end = loop {
                if let Some(end) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
                    break end;
                }
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => return,
                    Ok(count) => raw.extend_from_slice(&buffer[..count]),
                }
            };
            let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
            let mut body = raw[head_end + 4..].to_vec();
            let captured = Captured { head, body: Vec::new() };
            let length: usize = captured.header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
            while body.len() < length {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(count) => body.extend_from_slice(&buffer[..count]),
                }
            }
            let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = tx.send(Captured { body, ..captured });
        }
    });
    (format!("http://{address}/blobs/abc"), rx)
}

fn scratch(name: &str, contents: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-net-upload-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("blob.bin");
    std::fs::write(&path, contents).unwrap();
    path
}

/// The headers a presigned R2 PUT names.
fn signed_headers(size: usize) -> Vec<(String, String)> {
    vec![
        ("Content-Length".to_string(), size.to_string()),
        (
            "x-amz-checksum-sha256".to_string(),
            "uU0nuZNNPgilLlLX2n2r+sSE7+N6U4DukIj3rOLvzek=".to_string(),
        ),
        ("x-amz-meta-lodestone-upload".to_string(), "0123456789abcdef0123456789abcdef".to_string()),
    ]
}

#[tokio::test]
async fn a_put_carries_the_signed_headers_and_the_exact_file_bytes() {
    // Larger than one body piece, so the body streams in several.
    let contents: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    let path = scratch("good", &contents);
    let (url, mut requests) = serve("200 OK").await;
    let mut reports = Vec::new();
    put_file(
        &reqwest::Client::new(),
        &url,
        &signed_headers(contents.len()),
        &path,
        contents.len() as u64,
        |sent| reports.push(sent),
    )
    .await
    .unwrap();

    let request = requests.recv().await.unwrap();
    assert!(request.head.starts_with("PUT /blobs/abc HTTP/1.1"), "{}", request.head);
    assert_eq!(request.header("content-length"), Some(contents.len().to_string().as_str()));
    assert_eq!(request.header("transfer-encoding"), None, "the body must not be chunked");
    assert_eq!(
        request.header("x-amz-checksum-sha256"),
        Some("uU0nuZNNPgilLlLX2n2r+sSE7+N6U4DukIj3rOLvzek=")
    );
    assert_eq!(request.header("x-amz-meta-lodestone-upload"), Some("0123456789abcdef0123456789abcdef"));
    let lengths = request
        .head
        .lines()
        .filter(|line| line.to_ascii_lowercase().starts_with("content-length:"))
        .count();
    assert_eq!(lengths, 1, "one Content-Length header: {}", request.head);
    assert_eq!(request.body, contents);

    assert!(reports.len() > 1, "progress is reported as the body streams: {reports:?}");
    assert!(reports.windows(2).all(|pair| pair[0] < pair[1]), "{reports:?}");
    assert_eq!(reports.last().copied(), Some(contents.len() as u64));
}

#[tokio::test]
async fn an_empty_file_uploads_with_a_zero_length() {
    let path = scratch("empty", b"");
    let (url, mut requests) = serve("200 OK").await;
    put_file(&reqwest::Client::new(), &url, &signed_headers(0), &path, 0, |_| {})
        .await
        .unwrap();
    let request = requests.recv().await.unwrap();
    assert_eq!(request.header("content-length"), Some("0"));
    assert!(request.body.is_empty());
}

#[tokio::test]
async fn an_error_status_fails_the_upload() {
    let path = scratch("status", b"hello world");
    let (url, _requests) = serve("403 Forbidden").await;
    let error = put_file(&reqwest::Client::new(), &url, &signed_headers(11), &path, 11, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Status { status: 403, .. }), "{error}");
}

#[tokio::test]
async fn a_file_of_another_size_is_refused_before_anything_is_sent() {
    let path = scratch("size", b"hello world");
    let (url, mut requests) = serve("200 OK").await;
    let error = put_file(&reqwest::Client::new(), &url, &signed_headers(12), &path, 12, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Size { expected: 12, found: 11, .. }), "{error}");
    assert!(requests.try_recv().is_err(), "no request is sent");
}

#[tokio::test]
async fn a_missing_file_is_an_io_error() {
    let path = scratch("missing", b"").with_file_name("absent.bin");
    let error = put_file(&reqwest::Client::new(), "http://127.0.0.1:9/", &[], &path, 0, |_| {})
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Io { .. }), "{error}");
}
