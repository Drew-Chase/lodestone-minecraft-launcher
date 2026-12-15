use super::*;

const REQUEST: &str = r#"{"id": 4, "title": "Add shaders", "description": null, "status": "open", "author": {"username": "Linus"},
    "base_version_id": 12, "minecraft_version": "1.21.1", "loader": "fabric", "loader_version": "0.16.9", "file_count": 3,
    "total_bytes": 900, "merged_version_id": null, "created_at": "2026-12-10T09:00:00+00:00",
    "updated_at": "2026-12-10T09:00:00+00:00", "closed_at": null, "merged_at": null}"#;

#[test]
fn a_change_request_reads_its_author_base_and_game() {
    let request: ChangeRequest = serde_json::from_str(REQUEST).unwrap();
    assert_eq!(request.id, 4);
    assert_eq!(request.status, RequestStatus::Open);
    assert_eq!(request.author.username.as_deref(), Some("Linus"));
    assert_eq!(request.base_version_id, Some(12));
    assert_eq!(request.loader.as_deref(), Some("fabric"));
}

#[test]
fn an_unknown_status_reads_as_unknown() {
    let request: ChangeRequest = serde_json::from_str(&REQUEST.replace(r#""open""#, r#""draft""#)).unwrap();
    assert_eq!(request.status, RequestStatus::Unknown);
}

#[test]
fn a_detail_reads_both_sides_of_its_diff_and_its_comments() {
    let detail = format!(
        r#"{{"change_request": {REQUEST}, "files": [], "stale": true,
        "diff": {{"base": {{"added": [{{"path": "mods/a.jar", "sha256": "{0}", "size": 5}}], "changed": [], "removed": []}},
                  "head": {{"added": [], "changed": [], "removed": [{{"path": "config/b.toml", "sha256": "{0}", "size": 2}}]}}}},
        "comments": [{{"id": 1, "author": {{"username": null}}, "body": "Looks good", "created_at": "x", "updated_at": "x"}}]}}"#,
        "a".repeat(64)
    );
    let detail: RequestDetail = serde_json::from_str(&detail).unwrap();
    assert!(detail.stale);
    assert_eq!(detail.diff.base.added[0].path, "mods/a.jar");
    assert_eq!(detail.diff.head.as_ref().unwrap().removed[0].path, "config/b.toml");
    assert_eq!(detail.comments[0].author.username, None);
}

#[test]
fn a_detail_on_the_head_has_no_head_side() {
    let detail = format!(
        r#"{{"change_request": {REQUEST}, "files": [], "stale": false,
        "diff": {{"base": {{"added": [], "changed": [], "removed": []}}, "head": null}}, "comments": []}}"#
    );
    let detail: RequestDetail = serde_json::from_str(&detail).unwrap();
    assert!(detail.diff.head.is_none());
    assert!(detail.diff.base.is_empty());
}

#[test]
fn a_commit_reads_as_a_version_or_a_request() {
    let version = r#"{"version": {"id": 13, "created_at": "x", "file_count": 1, "total_bytes": 1, "pushed_by": null}}"#;
    assert!(matches!(serde_json::from_str::<Committed>(version).unwrap(), Committed::Version { version } if version.id == 13));
    let request = format!(r#"{{"change_request": {REQUEST}}}"#);
    assert!(matches!(serde_json::from_str::<Committed>(&request).unwrap(), Committed::Request { change_request } if change_request.id == 4));
}

#[test]
fn a_resolution_names_a_side_per_path_and_leaves_out_an_unasked_game() {
    let mut resolution = Resolution::default();
    resolution.files.insert("mods/a.jar".to_owned(), Side::Request);
    assert_eq!(serde_json::to_string(&resolution).unwrap(), r#"{"files":{"mods/a.jar":"request"}}"#);
    resolution.game = Some(Side::Head);
    assert_eq!(
        serde_json::to_string(&resolution).unwrap(),
        r#"{"files":{"mods/a.jar":"request"},"game":"head"}"#
    );
}

#[test]
fn an_update_leaves_out_the_title_it_keeps_but_sends_a_null_base() {
    let body = BeginRequest {
        title: None,
        description: None,
        base_version_id: None,
        files: Vec::new(),
        minecraft_version: "1.21.1".to_owned(),
        loader: Loader::Vanilla,
        loader_version: None,
        device_id: None,
    };
    let value = serde_json::to_value(&body).unwrap();
    assert!(value.get("title").is_none());
    assert!(value["base_version_id"].is_null());
    assert!(value["loader_version"].is_null());
    assert_eq!(value["loader"], "vanilla");
}

#[test]
fn a_request_reads_its_review_counts_and_defaults_them_when_absent() {
    let request: ChangeRequest = serde_json::from_str(REQUEST).unwrap();
    assert_eq!(request.reviews, ReviewCounts::default());

    let counted = REQUEST.replace(r#""file_count""#, r#""reviews": {"approved": 2, "changes_requested": 1}, "file_count""#);
    let request: ChangeRequest = serde_json::from_str(&counted).unwrap();
    assert_eq!(
        request.reviews,
        ReviewCounts {
            approved: 2,
            changes_requested: 1
        }
    );
}

#[test]
fn a_review_reads_its_state_and_staleness() {
    let review: Review = serde_json::from_str(
        r#"{"author": {"username": "Ada_L"}, "state": "changes_requested", "body": "Drop b", "stale": true,
            "created_at": "x", "updated_at": "y"}"#,
    )
    .unwrap();
    assert_eq!(review.state, ReviewState::ChangesRequested);
    assert!(review.stale);
    assert_eq!(review.body.as_deref(), Some("Drop b"));

    let unknown: Review = serde_json::from_str(
        r#"{"author": {"username": null}, "state": "commented", "body": null, "stale": false, "created_at": "x", "updated_at": "y"}"#,
    )
    .unwrap();
    assert_eq!(unknown.state, ReviewState::Unknown);
    assert_eq!(serde_json::to_value(ReviewState::Approved).unwrap(), "approved");
}
