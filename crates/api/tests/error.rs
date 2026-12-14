use super::*;

#[test]
fn every_known_code_reads_back_as_itself() {
    for code in ErrorCode::KNOWN {
        let parsed = ErrorCode::from_code(code);
        assert!(!matches!(parsed, ErrorCode::Unknown(_)), "{code} is known");
        assert_eq!(parsed.as_str(), *code);
    }
    assert_eq!(ErrorCode::from_code("stale_base"), ErrorCode::StaleBase);
    assert_eq!(ErrorCode::from_code("upload_incomplete"), ErrorCode::UploadIncomplete);
}

#[test]
fn an_unknown_code_is_kept_as_it_came() {
    let code = ErrorCode::from_code("brand_new_code");
    assert_eq!(code, ErrorCode::Unknown("brand_new_code".to_string()));
    assert_eq!(code.as_str(), "brand_new_code");
    assert_eq!(code.to_string(), "brand_new_code");
}

#[test]
fn an_answer_reads_its_code_retry_after_and_missing_blobs() {
    let mut headers = HeaderMap::new();
    headers.insert(RETRY_AFTER, "5".parse().unwrap());
    let error = Error::from_answer(400, &headers, br#"{"error": "slow_down"}"#);
    assert_eq!(error.code(), Some(&ErrorCode::SlowDown));
    assert_eq!(error.retry_after(), Some(Duration::from_secs(5)));
    assert!(!error.needs_sign_in());

    let error = Error::from_answer(409, &HeaderMap::new(), br#"{"error": "upload_incomplete", "missing": ["ab", "cd"]}"#);
    match &error {
        Error::Api {
            status,
            code,
            retry_after,
            missing,
            ..
        } => {
            assert_eq!(*status, 409);
            assert_eq!(code, &ErrorCode::UploadIncomplete);
            assert_eq!(*retry_after, None);
            assert_eq!(missing, &["ab".to_string(), "cd".to_string()]);
        }
        other => panic!("expected an API error, got {other}"),
    }
}

#[test]
fn a_merge_conflict_reads_its_paths_and_game() {
    let error = Error::from_answer(
        409,
        &HeaderMap::new(),
        br#"{"error": "merge_conflict", "paths": ["config/a.toml", "mods/b.jar"], "game": true}"#,
    );
    match &error {
        Error::Api {
            code, paths, game, missing, ..
        } => {
            assert_eq!(code, &ErrorCode::MergeConflict);
            assert_eq!(paths, &["config/a.toml".to_string(), "mods/b.jar".to_string()]);
            assert!(*game);
            assert!(missing.is_empty());
        }
        other => panic!("expected an API error, got {other}"),
    }

    let error = Error::from_answer(409, &HeaderMap::new(), br#"{"error": "upload_incomplete", "missing": []}"#);
    assert!(matches!(&error, Error::Api { paths, game: false, .. } if paths.is_empty()));
}

#[test]
fn a_body_with_no_code_keeps_its_status() {
    let error = Error::from_answer(502, &HeaderMap::new(), b"<html>Bad gateway</html>");
    assert!(
        matches!(&error, Error::Api { status: 502, code: ErrorCode::Unknown(code), .. } if code.is_empty()),
        "{error}"
    );
}

#[test]
fn spent_or_refused_tokens_need_a_new_sign_in() {
    for code in [
        "refresh_invalid",
        "refresh_reused",
        "refresh_expired",
        "invalid_token",
        "token_expired",
        "unauthorized",
    ] {
        let error = Error::from_answer(401, &HeaderMap::new(), format!(r#"{{"error": "{code}"}}"#).as_bytes());
        assert!(error.needs_sign_in(), "{code}");
    }
    let error = Error::from_answer(429, &HeaderMap::new(), br#"{"error": "rate_limited"}"#);
    assert!(!error.needs_sign_in());
}

#[test]
fn retry_after_reads_seconds_only() {
    let mut headers = HeaderMap::new();
    assert_eq!(retry_after(&headers), None);
    headers.insert(RETRY_AFTER, " 30 ".parse().unwrap());
    assert_eq!(retry_after(&headers), Some(30));
    headers.insert(RETRY_AFTER, "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap());
    assert_eq!(retry_after(&headers), None);
}
