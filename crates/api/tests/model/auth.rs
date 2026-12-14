use super::*;

const USER: &str = r#"{"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null,
    "username": "Alex", "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}"#;

#[test]
fn a_device_info_writes_the_three_fields_start_takes() {
    let info = DeviceInfo {
        name: "Desk".into(),
        os: "linux".into(),
        app_version: "0.8.2".into(),
    };
    assert_eq!(
        serde_json::to_value(&info).unwrap(),
        serde_json::json!({"name": "Desk", "os": "linux", "app_version": "0.8.2"})
    );
}

#[test]
fn a_device_grant_reads_the_session_and_the_device() {
    let body = format!(
        r#"{{"access_token": "access", "token_type": "Bearer", "expires_in": 900, "refresh_token": "refresh",
            "user": {USER}, "device": {{"id": 3, "name": "Desk"}}}}"#
    );
    let grant: DeviceGrant = serde_json::from_str(&body).unwrap();
    assert_eq!(grant.session.access_token, "access");
    assert_eq!(grant.session.refresh_token, "refresh");
    assert_eq!(grant.session.expires_in, 900);
    assert_eq!(grant.session.user.username.as_deref(), Some("Alex"));
    assert_eq!(grant.device, GrantedDevice { id: 3, name: "Desk".into() });
}

#[test]
fn debug_prints_never_carry_the_tokens() {
    let body = format!(
        r#"{{"access_token": "access-secret", "token_type": "Bearer", "expires_in": 900, "refresh_token": "refresh-secret",
            "user": {USER}}}"#
    );
    let session: Session = serde_json::from_str(&body).unwrap();
    let printed = format!("{session:?}");
    assert!(!printed.contains("access-secret") && !printed.contains("refresh-secret"), "{printed}");

    let code: DeviceCode = serde_json::from_str(
        r#"{"device_code": "device-secret", "user_code": "ABCD-EFGH", "verification_uri": "https://x/link",
            "verification_uri_complete": "https://x/link?code=ABCD-EFGH", "expires_in": 600, "interval": 5}"#,
    )
    .unwrap();
    let printed = format!("{code:?}");
    assert!(!printed.contains("device-secret") && printed.contains("ABCD-EFGH"), "{printed}");
    assert_eq!(code.interval, 5);
}
