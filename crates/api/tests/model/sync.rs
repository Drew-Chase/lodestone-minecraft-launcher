use super::*;

const VERSION: &str = r#"{"id": 12, "created_at": "2026-12-10T09:00:00+00:00", "file_count": 2, "total_bytes": 300,
    "pushed_by": "Alex", "minecraft_version": "1.21.1", "loader": "fabric", "loader_version": "0.16.9",
    "message": "Add Sodium", "parent_version_id": 11, "source_request_id": null}"#;

#[test]
fn a_version_summary_reads_its_game_and_history() {
    let version: VersionSummary = serde_json::from_str(VERSION).unwrap();
    assert_eq!(version.id, 12);
    assert_eq!(version.pushed_by.as_deref(), Some("Alex"));
    assert_eq!(version.minecraft_version.as_deref(), Some("1.21.1"));
    assert_eq!(version.loader.as_deref(), Some("fabric"));
    assert_eq!(version.loader_version.as_deref(), Some("0.16.9"));
    assert_eq!(version.message.as_deref(), Some("Add Sodium"));
    assert_eq!(version.parent_version_id, Some(11));
    assert_eq!(version.source_request_id, None);
}

#[test]
fn a_version_from_before_the_game_fields_still_reads() {
    let version: VersionSummary =
        serde_json::from_str(r#"{"id": 1, "created_at": "2026-12-01T09:00:00+00:00", "file_count": 0, "total_bytes": 0, "pushed_by": null}"#)
            .unwrap();
    assert_eq!(version.pushed_by, None);
    assert_eq!(version.minecraft_version, None);
    assert_eq!(version.parent_version_id, None);
}

#[test]
fn an_instance_reads_its_role_owner_and_latest_version() {
    let body = format!(
        r#"{{"id": 4, "name": "Survival", "role": "editor", "owner": {{"username": "Sam"}}, "latest_version": {VERSION},
            "created_at": "2026-12-01T09:00:00+00:00"}}"#
    );
    let instance: Instance = serde_json::from_str(&body).unwrap();
    assert_eq!(instance.role, Role::Editor);
    assert_eq!(instance.owner.username.as_deref(), Some("Sam"));
    assert_eq!(instance.latest_version.map(|version| version.id), Some(12));

    let fresh: Instance = serde_json::from_str(
        r#"{"id": 5, "name": "New", "role": "steward", "owner": {"username": null}, "latest_version": null,
            "created_at": "2026-12-01T09:00:00+00:00"}"#,
    )
    .unwrap();
    assert_eq!(fresh.role, Role::Unknown);
    assert_eq!(fresh.latest_version, None);
    assert!(!fresh.frozen);
    assert_eq!(fresh.deletes_at, None);

    let frozen: Instance = serde_json::from_str(
        r#"{"id": 6, "name": "Old", "role": "owner", "owner": {"username": "Sam"}, "latest_version": null,
            "created_at": "x", "frozen": true, "deletes_at": "2027-03-01T00:00:00+00:00"}"#,
    )
    .unwrap();
    assert!(frozen.frozen);
    assert_eq!(frozen.deletes_at.as_deref(), Some("2027-03-01T00:00:00+00:00"));
}

#[test]
fn begin_upload_sends_a_null_loader_version_and_leaves_out_what_is_unset() {
    let upload = BeginUpload {
        files: vec![ManifestFile {
            path: "options.txt".into(),
            sha256: "a".repeat(64),
            size: 10,
            mtime_ms: 1_700_000_000_000,
        }],
        base_version_id: None,
        device_id: None,
        minecraft_version: "1.21.1".into(),
        loader: Loader::Vanilla,
        loader_version: None,
        message: None,
    };
    assert_eq!(
        serde_json::to_value(&upload).unwrap(),
        serde_json::json!({
            "files": [{"path": "options.txt", "sha256": "a".repeat(64), "size": 10, "mtime_ms": 1_700_000_000_000_i64}],
            "base_version_id": null,
            "minecraft_version": "1.21.1",
            "loader": "vanilla",
            "loader_version": null,
        })
    );

    let neoforge = BeginUpload {
        base_version_id: Some(12),
        device_id: Some(3),
        loader: Loader::NeoForge,
        loader_version: Some("21.1.77".into()),
        message: Some("Update".into()),
        ..upload
    };
    let value = serde_json::to_value(&neoforge).unwrap();
    assert_eq!(value["loader"], "neoforge");
    assert_eq!(value["device_id"], 3);
    assert_eq!(value["message"], "Update");
    assert_eq!(value["base_version_id"], 12);
}

#[test]
fn an_upload_session_reads_its_signed_headers_and_an_empty_list_as_none() {
    let session: UploadSession = serde_json::from_str(
        r#"{"upload_id": "0123456789abcdef0123456789abcdef", "expires_at": "2026-12-10T10:00:00+00:00", "reused": 4,
            "uploads": [
                {"sha256": "ab", "size": 3, "url": "https://r2/blobs/ab",
                 "headers": {"x-amz-checksum-sha256": "q83v", "Content-Length": "3"}},
                {"sha256": "cd", "size": 0, "url": "https://r2/blobs/cd", "headers": []}
            ]}"#,
    )
    .unwrap();
    assert_eq!(session.reused, 4);
    assert_eq!(
        session.uploads[0].header_pairs(),
        vec![
            ("Content-Length".to_string(), "3".to_string()),
            ("x-amz-checksum-sha256".to_string(), "q83v".to_string()),
        ]
    );
    assert!(session.uploads[1].headers.is_empty());
}

#[test]
fn a_version_detail_reads_its_files() {
    let body = format!(
        r#"{{"version": {VERSION}, "files": [{{"path": "mods/sodium.jar", "sha256": "ab", "size": 200,
            "mtime_ms": 1700000000000, "url": "https://r2/blobs/ab?sig"}}]}}"#
    );
    let detail: VersionDetail = serde_json::from_str(&body).unwrap();
    assert_eq!(detail.version.id, 12);
    assert_eq!(detail.files[0].path, "mods/sodium.jar");
    assert_eq!(detail.files[0].url, "https://r2/blobs/ab?sig");
}

#[test]
fn fresh_upload_urls_read_like_a_begun_uploads() {
    let urls: UploadUrls = serde_json::from_str(
        r#"{"expires_at": "2026-12-14T21:00:00+00:00",
            "uploads": [{"sha256": "ab", "size": 5, "url": "https://blobs.test/put/x",
                         "headers": {"x-amz-meta-lodestone-upload": "0123"}}]}"#,
    )
    .unwrap();
    assert_eq!(urls.expires_at, "2026-12-14T21:00:00+00:00");
    assert_eq!(
        urls.uploads[0].header_pairs(),
        vec![("x-amz-meta-lodestone-upload".to_owned(), "0123".to_owned())]
    );
    let none: UploadUrls = serde_json::from_str(r#"{"expires_at": "2026-12-14T21:00:00+00:00", "uploads": []}"#).unwrap();
    assert!(none.uploads.is_empty());
}
