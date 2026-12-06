use super::*;

#[test]
fn an_error_body_gives_its_message() {
    assert_eq!(error_message(r#"{"error":"too many values"}"#), "too many values");
    assert_eq!(error_message("  plain text "), "plain text");
    assert_eq!(error_message(&"x".repeat(500)).len(), 200);
}

#[test]
fn retry_after_reads_seconds_only() {
    let mut headers = reqwest::header::HeaderMap::new();
    assert_eq!(retry_after(&headers), None);
    headers.insert(reqwest::header::RETRY_AFTER, "12".parse().expect("a header value"));
    assert_eq!(retry_after(&headers), Some(Duration::from_secs(12)));
    headers.insert(
        reqwest::header::RETRY_AFTER,
        "Wed, 21 Oct 2026 07:28:00 GMT".parse().expect("a header value"),
    );
    assert_eq!(retry_after(&headers), None);
}
