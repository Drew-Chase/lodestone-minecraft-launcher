use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use super::*;
use crate::ErrorCode;
use crate::model::{Loader, ManifestFile, Role};

/// One request as the server read it.
struct Captured {
    method: String,
    path: String,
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

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

/// A server that records each request and answers it with `status`, the extra header lines in `headers` and `body`. Returns a
/// client for it, as the API's base address `/api`, and the recorded requests.
async fn serve(status: &'static str, headers: &'static str, body: &'static str) -> (Client, mpsc::UnboundedReceiver<Captured>) {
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
            let mut request_line = head.lines().next().unwrap_or_default().split(' ');
            let mut captured = Captured {
                method: request_line.next().unwrap_or_default().to_owned(),
                path: request_line.next().unwrap_or_default().to_owned(),
                head: head.clone(),
                body: raw[head_end + 4..].to_vec(),
            };
            let length: usize = captured.header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
            while captured.body.len() < length {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(count) => captured.body.extend_from_slice(&buffer[..count]),
                }
            }
            let answer = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = tx.send(captured);
        }
    });
    (Client::new(format!("http://{address}/api/"), "lodestone-test"), rx)
}

const USER: &str = r#"{"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": "Alex", "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}"#;

const SESSION: &str = r#"{"access_token": "new-access", "token_type": "Bearer", "expires_in": 900, "refresh_token": "new-refresh", "user": {"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": "Alex", "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}}"#;

const VERSION: &str = r#"{"version": {"id": 12, "created_at": "2026-12-10T09:00:00+00:00", "file_count": 1, "total_bytes": 200, "pushed_by": "Alex", "minecraft_version": "1.21.1", "loader": "fabric", "loader_version": "0.16.9", "message": null, "parent_version_id": 11, "source_request_id": null}}"#;

#[test]
fn the_base_address_loses_its_trailing_slash() {
    assert_eq!(Client::new("https://example.com/api/", "test").base_url(), "https://example.com/api");
}

#[test]
fn a_path_segment_never_adds_or_climbs_one() {
    assert_eq!(segment("0123abcDEF_-~"), "0123abcDEF_-~");
    assert_eq!(segment("../a b/c"), "%2E%2E%2Fa%20b%2Fc");
}

#[tokio::test]
async fn refresh_sends_the_launcher_header_and_the_token_in_the_body() {
    let (client, mut requests) = serve("200 OK", "", SESSION).await;
    let session = client.refresh("old-refresh").await.unwrap();
    assert_eq!(session.access_token, "new-access");
    assert_eq!(session.refresh_token, "new-refresh");
    assert_eq!(session.user.username.as_deref(), Some("Alex"));

    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/api/auth/refresh"));
    assert_eq!(request.header("x-lodestone-client"), Some("launcher"));
    assert_eq!(request.header("authorization"), None);
    assert_eq!(request.header("user-agent"), Some("lodestone-test"));
    assert_eq!(request.json(), serde_json::json!({"refresh_token": "old-refresh"}));
}

#[tokio::test]
async fn logout_takes_an_empty_204() {
    let (client, mut requests) = serve("204 No Content", "", "").await;
    client.logout("old-refresh").await.unwrap();
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/api/auth/logout"));
    assert_eq!(request.header("x-lodestone-client"), Some("launcher"));
    assert_eq!(request.json(), serde_json::json!({"refresh_token": "old-refresh"}));
}

#[tokio::test]
async fn me_sends_the_bearer_token_and_reads_the_user() {
    let (client, mut requests) = serve("200 OK", "", r#"{"user": {"id": 1, "email": "a@example.com", "email_verified": false, "display_name": "A", "username": null, "presence_hidden": true, "created_at": "2026-11-05T12:00:00+00:00"}}"#).await;
    let user = client.me("the-access").await.unwrap();
    assert_eq!(user.display_name.as_deref(), Some("A"));
    assert!(user.presence_hidden);
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("GET", "/api/me"));
    assert_eq!(request.header("authorization"), Some("Bearer the-access"));
}

#[tokio::test]
async fn device_start_and_token_post_their_bodies_without_a_token() {
    let (client, mut requests) = serve(
        "200 OK",
        "",
        r#"{"device_code": "dc", "user_code": "ABCD-EFGH", "verification_uri": "http://x/link", "verification_uri_complete": "http://x/link?code=ABCD-EFGH", "expires_in": 600, "interval": 5}"#,
    )
    .await;
    let info = crate::model::DeviceInfo {
        name: "Desk".into(),
        os: "windows".into(),
        app_version: "0.8.2".into(),
    };
    let code = client.device_start(&info).await.unwrap();
    assert_eq!(code.user_code, "ABCD-EFGH");
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/api/device/start"));
    assert_eq!(request.header("authorization"), None);
    assert_eq!(
        request.json(),
        serde_json::json!({"name": "Desk", "os": "windows", "app_version": "0.8.2"})
    );
}

#[tokio::test]
async fn a_pending_poll_slows_down_with_its_retry_after() {
    let (client, mut requests) = serve("400 Bad Request", "Retry-After: 5\r\n", r#"{"error": "slow_down"}"#).await;
    let error = client.device_token("dc").await.unwrap_err();
    assert_eq!(error.code(), Some(&ErrorCode::SlowDown));
    assert_eq!(error.retry_after(), Some(std::time::Duration::from_secs(5)));
    let request = requests.recv().await.unwrap();
    assert_eq!(request.path, "/api/device/token");
    assert_eq!(request.json(), serde_json::json!({"device_code": "dc"}));
}

#[tokio::test]
async fn an_approved_poll_reads_the_session_and_its_device() {
    let body: &'static str = Box::leak(
        format!(r#"{{"access_token": "a", "token_type": "Bearer", "expires_in": 900, "refresh_token": "r", "user": {USER}, "device": {{"id": 9, "name": "Desk"}}}}"#)
            .into_boxed_str(),
    );
    let (client, _requests) = serve("200 OK", "", body).await;
    let grant = client.device_token("dc").await.unwrap();
    assert_eq!(grant.device.id, 9);
    assert_eq!(grant.session.refresh_token, "r");
}

#[tokio::test]
async fn a_refused_refresh_needs_a_new_sign_in() {
    let (client, _requests) = serve("401 Unauthorized", "", r#"{"error": "refresh_reused"}"#).await;
    let error = client.refresh("spent").await.unwrap_err();
    assert!(
        matches!(
            &error,
            Error::Api {
                status: 401,
                code: ErrorCode::RefreshReused,
                ..
            }
        ),
        "{error}"
    );
    assert!(error.needs_sign_in());
}

#[tokio::test]
async fn an_unknown_code_comes_back_as_unknown() {
    let (client, _requests) = serve("418 I'm a teapot", "", r#"{"error": "teapot"}"#).await;
    let error = client.storage("t").await.unwrap_err();
    assert_eq!(error.code(), Some(&ErrorCode::Unknown("teapot".to_string())));
}

#[tokio::test]
async fn sessions_are_listed_and_revoked_by_their_family_id() {
    let (client, mut requests) = serve(
        "200 OK",
        "",
        r#"{"sessions": [{"id": "fam1", "client": "web", "created_at": "2026-12-01T10:00:00+00:00", "last_used_at": "2026-12-02T10:00:00+00:00", "current": false}]}"#,
    )
    .await;
    let sessions = client.sessions("t").await.unwrap();
    assert_eq!(sessions[0].id, "fam1");
    assert!(!sessions[0].current);
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("GET", "/api/account/sessions"));

    let (client, mut requests) = serve("204 No Content", "", "").await;
    client.revoke_session("t", "fam1").await.unwrap();
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("DELETE", "/api/account/sessions/fam1"));
    assert_eq!(request.header("authorization"), Some("Bearer t"));
}

#[tokio::test]
async fn revoking_other_sessions_returns_the_count() {
    let (client, mut requests) = serve("200 OK", "", r#"{"status": "revoked", "count": 3}"#).await;
    assert_eq!(client.revoke_other_sessions("t").await.unwrap(), 3);
    let request = requests.recv().await.unwrap();
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("POST", "/api/account/sessions/revoke-others")
    );
}

#[tokio::test]
async fn a_device_is_revoked_by_its_id() {
    let (client, mut requests) = serve("204 No Content", "", "").await;
    client.revoke_device("t", 7).await.unwrap();
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("DELETE", "/api/devices/7"));
}

#[tokio::test]
async fn a_username_is_set_and_read_back() {
    let (client, mut requests) = serve("200 OK", "", r#"{"username": "Alex_2"}"#).await;
    assert_eq!(client.set_username("t", "Alex_2").await.unwrap(), "Alex_2");
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/api/account/username"));
    assert_eq!(request.json(), serde_json::json!({"username": "Alex_2"}));
}

#[tokio::test]
async fn an_instance_is_created_and_read_from_its_wrapper() {
    let (client, mut requests) = serve(
        "201 Created",
        "",
        r#"{"instance": {"id": 4, "name": "Survival", "role": "owner", "owner": {"username": "Alex"}, "latest_version": null, "created_at": "2026-12-01T09:00:00+00:00"}}"#,
    )
    .await;
    let instance = client.create_instance("t", "Survival").await.unwrap();
    assert_eq!(instance.id, 4);
    assert_eq!(instance.role, Role::Owner);
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/api/instances"));
    assert_eq!(request.json(), serde_json::json!({"name": "Survival"}));
}

#[tokio::test]
async fn begin_upload_posts_the_manifest_and_the_game() {
    let (client, mut requests) = serve(
        "201 Created",
        "",
        r#"{"upload_id": "0123456789abcdef0123456789abcdef", "expires_at": "2026-12-10T10:00:00+00:00", "reused": 0, "uploads": [{"sha256": "ab", "size": 3, "url": "http://r2/blobs/ab", "headers": {"x-amz-meta-lodestone-upload": "0123456789abcdef0123456789abcdef"}}]}"#,
    )
    .await;
    let upload = BeginUpload {
        files: vec![ManifestFile {
            path: "mods/a.jar".into(),
            sha256: "ab".into(),
            size: 3,
            mtime_ms: 5,
        }],
        base_version_id: Some(7),
        device_id: Some(9),
        minecraft_version: "1.21.1".into(),
        loader: Loader::Fabric,
        loader_version: Some("0.16.9".into()),
        message: None,
    };
    let session = client.begin_upload("t", 4, &upload).await.unwrap();
    assert_eq!(
        session.uploads[0].headers["x-amz-meta-lodestone-upload"],
        "0123456789abcdef0123456789abcdef"
    );
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/api/instances/4/uploads"));
    assert_eq!(request.json()["loader"], "fabric");
    assert_eq!(request.json()["device_id"], 9);
    assert_eq!(request.json()["base_version_id"], 7);
}

#[tokio::test]
async fn a_commit_returns_the_version_it_wrote() {
    let (client, mut requests) = serve("201 Created", "", VERSION).await;
    let version = client.commit_upload("t", 4, "0123456789abcdef0123456789abcdef").await.unwrap();
    assert_eq!(version.id, 12);
    assert_eq!(version.parent_version_id, Some(11));
    let request = requests.recv().await.unwrap();
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("POST", "/api/instances/4/uploads/0123456789abcdef0123456789abcdef/commit")
    );
}

#[tokio::test]
async fn an_incomplete_commit_lists_the_missing_blobs() {
    let (client, _requests) = serve("409 Conflict", "", r#"{"error": "upload_incomplete", "missing": ["ab"]}"#).await;
    let error = client.commit_upload("t", 4, "0123456789abcdef0123456789abcdef").await.unwrap_err();
    match error {
        Error::Api { status, code, missing, .. } => {
            assert_eq!(status, 409);
            assert_eq!(code, ErrorCode::UploadIncomplete);
            assert_eq!(missing, vec!["ab".to_string()]);
        }
        other => panic!("expected an API error, got {other}"),
    }
}

#[tokio::test]
async fn versions_are_read_by_list_latest_and_id() {
    let (client, mut requests) = serve(
        "200 OK",
        "",
        r#"{"versions": [{"id": 12, "created_at": "2026-12-10T09:00:00+00:00", "file_count": 1, "total_bytes": 200, "pushed_by": null}]}"#,
    )
    .await;
    let versions = client.versions("t", 4).await.unwrap();
    assert_eq!(versions[0].id, 12);
    assert_eq!(requests.recv().await.unwrap().path, "/api/instances/4/versions");

    let (client, mut requests) = serve(
        "200 OK",
        "",
        r#"{"version": {"id": 12, "created_at": "2026-12-10T09:00:00+00:00", "file_count": 1, "total_bytes": 200, "pushed_by": "Alex"}, "files": [{"path": "mods/a.jar", "sha256": "ab", "size": 200, "mtime_ms": 5, "url": "http://r2/blobs/ab"}]}"#,
    )
    .await;
    let latest = client.latest_version("t", 4).await.unwrap();
    assert_eq!(latest.files[0].path, "mods/a.jar");
    assert_eq!(requests.recv().await.unwrap().path, "/api/instances/4/versions/latest");
    let one = client.version("t", 4, 12).await.unwrap();
    assert_eq!(one.version.id, 12);
    assert_eq!(requests.recv().await.unwrap().path, "/api/instances/4/versions/12");
}

#[tokio::test]
async fn storage_instances_and_deletes_reach_their_routes() {
    let (client, mut requests) = serve(
        "200 OK",
        "",
        r#"{"used_bytes": 10, "limit_bytes": 100000000000, "plan": "solo", "name": "Solo Sync"}"#,
    )
    .await;
    let storage = client.storage("t").await.unwrap();
    assert_eq!(storage.limit_bytes, 100_000_000_000);
    assert_eq!(requests.recv().await.unwrap().path, "/api/storage");

    let (client, mut requests) = serve("200 OK", "", r#"{"instances": []}"#).await;
    assert!(client.instances("t").await.unwrap().is_empty());
    assert_eq!(requests.recv().await.unwrap().path, "/api/instances");

    let (client, mut requests) = serve("204 No Content", "", "").await;
    client.delete_instance("t", 4).await.unwrap();
    let request = requests.recv().await.unwrap();
    assert_eq!((request.method.as_str(), request.path.as_str()), ("DELETE", "/api/instances/4"));
}

#[tokio::test]
async fn a_success_that_is_not_the_expected_json_is_a_body_error() {
    let (client, _requests) = serve("200 OK", "", "<html>not json</html>").await;
    let error = client.instance("t", 4).await.unwrap_err();
    assert!(matches!(error, Error::Body(_)), "{error}");
}
