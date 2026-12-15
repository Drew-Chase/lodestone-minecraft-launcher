use crate::app::cloud::push::Kind;
use lodestone_api::model::Loader;

use super::*;

fn api(code: &str, missing: &[&str]) -> Error {
    Error::Api {
        status: 409,
        code: ErrorCode::from_code(code),
        retry_after: Some(30),
        missing: missing.iter().map(|sha| (*sha).to_owned()).collect(),
        paths: Vec::new(),
        game: false,
    }
}

fn target() -> Target {
    Target {
        cloud_id: 7,
        base_version_id: Some(3),
        device_id: Some(2),
        minecraft_version: "1.21.1".into(),
        loader: Loader::Fabric,
        loader_version: Some("0.16.9".into()),
        message: Some("Add Sodium".into()),
        kind: Kind::Version,
    }
}

fn file(path: &str, sha256: &str, size: u64) -> FileEntry {
    FileEntry {
        path: path.into(),
        sha256: sha256.into(),
        size,
        mtime_ms: 1,
    }
}

#[test]
fn api_failures_name_what_the_person_can_do() {
    assert_eq!(api_failure(&api("version_conflict", &[])), PushError::VersionConflict);
    assert_eq!(api_failure(&api("quota_exceeded", &[])), PushError::QuotaExceeded);
    assert_eq!(api_failure(&api("plan_required", &[])), PushError::PlanRequired);
    assert_eq!(api_failure(&api("forbidden", &[])), PushError::NotOwner);
    assert_eq!(api_failure(&api("storage_unavailable", &[])), PushError::Unreachable);
    assert_eq!(api_failure(&api("unauthorized", &[])), PushError::SignedOut);
    assert_eq!(
        api_failure(&api("rate_limited", &[])),
        PushError::RateLimited {
            retry_after: Some(Duration::from_secs(30))
        }
    );
    assert_eq!(api_failure(&api("invalid_manifest", &[])), PushError::Refused("invalid_manifest".into()));
}

#[test]
fn missing_blobs_are_sent_again_until_the_last_round() {
    let incomplete = api("upload_incomplete", &["ab"]);
    assert_eq!(after_commit(&incomplete, 1, false), AfterCommit::PutAgain(vec!["ab".into()]));
    assert_eq!(after_commit(&incomplete, MAX_ROUNDS - 1, true), AfterCommit::PutAgain(vec!["ab".into()]));
    assert_eq!(
        after_commit(&incomplete, MAX_ROUNDS, false),
        AfterCommit::Stop(PushError::Incomplete(vec!["ab".into()]))
    );
}

#[test]
fn an_expired_session_is_begun_again_once() {
    let expired = api("upload_expired", &[]);
    assert_eq!(after_commit(&expired, 1, false), AfterCommit::BeginAgain);
    assert_eq!(after_commit(&expired, 1, true), AfterCommit::Stop(PushError::TooSlow));
    assert_eq!(
        after_commit(&api("version_conflict", &[]), 1, false),
        AfterCommit::Stop(PushError::VersionConflict)
    );
}

#[test]
fn addresses_are_replaced_before_their_last_two_minutes() {
    let issued = Instant::now();
    assert!(!urls_stale(issued, issued));
    assert!(!urls_stale(issued, issued + URL_LIFETIME - URL_MARGIN - Duration::from_secs(1)));
    assert!(urls_stale(issued, issued + URL_LIFETIME - URL_MARGIN));
    assert!(urls_stale(issued, issued + URL_LIFETIME * 2));
}

#[test]
fn the_digest_follows_paths_contents_and_sizes() {
    let files = [file("mods/a.jar", "aa", 1), file("config/b.toml", "bb", 2)];
    assert_eq!(digest(&files), digest(&files.clone()));
    assert_ne!(digest(&files), digest(&[file("mods/a.jar", "aa", 1)]));
    assert_ne!(digest(&files), digest(&[file("mods/a.jar", "ab", 1), file("config/b.toml", "bb", 2)]));
    assert_ne!(digest(&files), digest(&[file("mods/c.jar", "aa", 1), file("config/b.toml", "bb", 2)]));
    assert_ne!(digest(&files), digest(&[file("mods/a.jar", "aa", 3), file("config/b.toml", "bb", 2)]));
}

#[test]
fn a_push_carries_on_only_with_the_same_target_files_and_time_left() {
    let journal = Journal::new("up".into(), 10_000, "d1".into(), target());
    assert_eq!(resume_from(Some(&journal), &target(), "d1", 1_000), Some("up".into()));
    assert_eq!(resume_from(None, &target(), "d1", 1_000), None);
    assert_eq!(resume_from(Some(&journal), &target(), "d2", 1_000), None);
    assert_eq!(resume_from(Some(&journal), &target(), "d1", 10_000 - RESUME_MARGIN_SECS), None);
    let moved = Target {
        base_version_id: Some(4),
        ..target()
    };
    assert_eq!(resume_from(Some(&journal), &moved, "d1", 1_000), None);
}

#[test]
fn only_passing_failures_keep_the_journal() {
    assert!(keeps_journal(&PushError::Cancelled));
    assert!(keeps_journal(&PushError::Unreachable));
    assert!(keeps_journal(&PushError::SignedOut));
    assert!(!keeps_journal(&PushError::VersionConflict));
    assert!(!keeps_journal(&PushError::TooSlow));
    assert!(!keeps_journal(&PushError::Incomplete(Vec::new())));
}
