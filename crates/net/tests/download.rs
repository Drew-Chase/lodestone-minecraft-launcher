use std::path::PathBuf;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

#[test]
fn the_curseforge_cdn_gets_a_browser_agent_and_no_other_host_does() {
    assert_eq!(agent_for("https://mediafilez.forgecdn.net/files/9394/38/a.zip"), Some(BROWSER_AGENT));
    assert_eq!(agent_for("https://edge.forgecdn.net/files/9323/162/a.jar"), Some(BROWSER_AGENT));
    assert_eq!(agent_for("https://forgecdn.net/files/1/2/a.jar"), Some(BROWSER_AGENT));
    assert_eq!(agent_for("https://cdn.modrinth.com/data/abc/versions/1/a.jar"), None);
    assert_eq!(agent_for("https://forgecdn.net.example.com/a.jar"), None);
    assert_eq!(agent_for("not a url"), None);
}

/// A one-shot HTTP server that answers every request with `status` and `body`. Returns its address.
async fn serve(status: &'static str, body: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(body).await;
        }
    });
    format!("http://{address}/file")
}

/// An HTTP server that answers its first `failures` requests with `status` and every later one with `body`. Returns its
/// address and the count of requests it has answered.
async fn serve_after(failures: usize, status: &'static str, body: &'static [u8]) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let answered = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = std::sync::Arc::clone(&answered);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            let failing = count.fetch_add(1, Ordering::SeqCst) < failures;
            let (line, sent): (&str, &[u8]) = if failing { (status, b"busy") } else { ("200 OK", body) };
            let head = format!("HTTP/1.1 {line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", sent.len());
            let _ = stream.write_all(head.as_bytes()).await;
            let _ = stream.write_all(sent).await;
        }
    });
    (format!("http://{address}/file"), answered)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-net-download-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The files in `dir`, by name.
fn listing(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

const BODY: &[u8] = b"hello world";
/// The SHA-1 of `BODY`.
const BODY_SHA1: &str = "2aae6c35c94fcfb415dbe95f408b9ce91ee846ed";

#[tokio::test]
async fn a_good_download_lands_at_its_path_and_leaves_no_part_file() {
    let url = serve("200 OK", BODY).await;
    let dir = scratch("good");
    let target = Target {
        url,
        path: dir.join("a.jar"),
        sha1: Some(BODY_SHA1.to_uppercase()),
        size: Some(BODY.len() as u64),
        sha256: None,
    };
    let mut seen = 0;
    let written = fetch(&reqwest::Client::new(), &target, |received, _| seen = received).await.unwrap();
    assert_eq!(written, BODY.len() as u64);
    assert_eq!(seen, BODY.len() as u64);
    assert_eq!(std::fs::read(&target.path).unwrap(), BODY);
    assert_eq!(listing(&dir), vec!["a.jar".to_string()]);
}

#[tokio::test]
async fn an_error_status_writes_nothing() {
    let url = serve("404 Not Found", b"<html>missing</html>").await;
    let dir = scratch("status");
    let target = Target::unchecked(url, dir.join("a.jar"));
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    assert!(matches!(error, Error::Status { status: 404, .. }), "{error}");
    assert!(listing(&dir).is_empty());
}

#[tokio::test]
async fn a_wrong_hash_leaves_the_old_file_alone() {
    let url = serve("200 OK", BODY).await;
    let dir = scratch("hash");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.jar"), b"old").unwrap();
    let target = Target {
        url,
        path: dir.join("a.jar"),
        sha1: Some("0000000000000000000000000000000000000000".to_string()),
        size: None,
        sha256: None,
    };
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    assert!(matches!(error, Error::Sha1 { .. }), "{error}");
    assert_eq!(std::fs::read(dir.join("a.jar")).unwrap(), b"old");
    assert_eq!(listing(&dir), vec!["a.jar".to_string()]);
}

#[tokio::test]
async fn a_wrong_size_fails() {
    let url = serve("200 OK", BODY).await;
    let dir = scratch("size");
    let target = Target {
        url,
        path: dir.join("a.jar"),
        sha1: None,
        size: Some(3),
        sha256: None,
    };
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    assert!(matches!(error, Error::Size { expected: 3, .. }), "{error}");
    assert!(!dir.join("a.jar").exists());
}

/// The SHA-256 of `BODY`.
const BODY_SHA256: &str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";

#[test]
fn sha256_helpers_hash_bytes_and_files_as_lowercase_hex() {
    assert_eq!(sha256_hex(BODY), BODY_SHA256);
    let dir = scratch("sha256-file");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.jar"), BODY).unwrap();
    assert_eq!(sha256_of_file(&dir.join("a.jar")).unwrap(), BODY_SHA256);
}

#[tokio::test]
async fn a_matching_sha256_in_either_case_lands_the_file() {
    let url = serve("200 OK", BODY).await;
    let dir = scratch("sha256-good");
    let target = Target::unchecked(url, dir.join("a.jar")).with_sha256(BODY_SHA256.to_uppercase());
    let written = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap();
    assert_eq!(written, BODY.len() as u64);
    assert_eq!(std::fs::read(&target.path).unwrap(), BODY);
    assert_eq!(listing(&dir), vec!["a.jar".to_string()]);
}

#[tokio::test]
async fn a_wrong_sha256_fails_and_leaves_the_old_file_alone() {
    let url = serve("200 OK", BODY).await;
    let dir = scratch("sha256-bad");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.jar"), b"old").unwrap();
    let target = Target {
        sha1: Some(BODY_SHA1.to_string()),
        ..Target::unchecked(url, dir.join("a.jar")).with_sha256("0".repeat(64))
    };
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    match &error {
        Error::Sha256 { expected, received, .. } => {
            assert_eq!(expected, &"0".repeat(64));
            assert_eq!(received, BODY_SHA256);
        }
        other => panic!("expected a SHA-256 error, got {other}"),
    }
    assert!(error.to_string().contains("SHA-256"), "{error}");
    assert_eq!(std::fs::read(dir.join("a.jar")).unwrap(), b"old");
    assert_eq!(listing(&dir), vec!["a.jar".to_string()]);
}

#[tokio::test]
async fn a_busy_server_is_asked_again_and_the_file_lands() {
    let (url, answered) = serve_after(2, "503 Service Unavailable", BODY).await;
    let dir = scratch("retry");
    let target = Target {
        url,
        path: dir.join("a.jar"),
        sha1: Some(BODY_SHA1.to_string()),
        size: None,
        sha256: None,
    };
    let written = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap();
    assert_eq!(written, BODY.len() as u64);
    assert_eq!(answered.load(Ordering::SeqCst), 3, "two busy answers, then the file");
    assert_eq!(std::fs::read(&target.path).unwrap(), BODY);
    assert_eq!(listing(&dir), vec!["a.jar".to_string()]);
}

#[tokio::test]
async fn a_server_that_stays_busy_fails_after_the_retries() {
    let (url, answered) = serve_after(usize::MAX, "429 Too Many Requests", BODY).await;
    let dir = scratch("busy");
    let target = Target::unchecked(url, dir.join("a.jar"));
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    assert!(matches!(error, Error::Status { status: 429, .. }), "{error}");
    assert_eq!(answered.load(Ordering::SeqCst), 1 + RETRIES as usize);
    assert!(listing(&dir).is_empty());
}

#[tokio::test]
async fn a_missing_file_is_not_asked_for_again() {
    let (url, answered) = serve_after(usize::MAX, "404 Not Found", BODY).await;
    let dir = scratch("missing");
    let target = Target::unchecked(url, dir.join("a.jar"));
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    assert!(matches!(error, Error::Status { status: 404, .. }), "{error}");
    assert_eq!(answered.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_file_that_fails_its_checks_is_not_downloaded_again() {
    let (url, answered) = serve_after(0, "200 OK", BODY).await;
    let dir = scratch("unchecked-retry");
    let target = Target {
        url,
        path: dir.join("a.jar"),
        sha1: Some("0000000000000000000000000000000000000000".to_string()),
        size: None,
        sha256: None,
    };
    let error = fetch(&reqwest::Client::new(), &target, |_, _| {}).await.unwrap_err();
    assert!(matches!(error, Error::Sha1 { .. }), "{error}");
    assert_eq!(answered.load(Ordering::SeqCst), 1, "the same bytes would fail the same check");
}

#[test]
fn only_failures_that_may_pass_are_tried_again() {
    let status = |status: u16| Error::Status {
        url: "https://example.com/a.jar".to_string(),
        status,
    };
    for busy in [408, 425, 429, 500, 502, 503, 504] {
        assert!(status(busy).is_transient(), "{busy}");
    }
    for final_answer in [400, 401, 403, 404, 410, 451] {
        assert!(!status(final_answer).is_transient(), "{final_answer}");
    }
    let size = Error::Size {
        url: "https://example.com/a.jar".to_string(),
        expected: 2,
        received: 1,
    };
    assert!(!size.is_transient());
}
