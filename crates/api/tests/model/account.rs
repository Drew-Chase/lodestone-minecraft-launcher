use super::*;

#[test]
fn a_user_reads_with_its_optional_fields_empty() {
    let user: User = serde_json::from_str(
        r#"{"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": null,
            "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}"#,
    )
    .unwrap();
    assert_eq!(user.id, 1);
    assert!(user.email_verified);
    assert_eq!(user.username, None);
    assert_eq!(user.created_at, "2026-11-05T12:00:00+00:00");
}

#[test]
fn devices_read_with_an_unlimited_allowance_and_a_device_never_seen() {
    let devices: Devices = serde_json::from_str(
        r#"{"devices": [{"id": 7, "name": "Desk", "os": "windows", "app_version": "0.8.2",
            "created_at": "2026-12-01T10:00:00+00:00", "last_seen_at": null}], "limit": null}"#,
    )
    .unwrap();
    assert_eq!(devices.limit, None);
    assert_eq!(devices.devices[0].id, 7);
    assert_eq!(devices.devices[0].last_seen_at, None);
}

#[test]
fn an_active_session_reads_with_its_family_id() {
    let session: ActiveSession = serde_json::from_str(
        r#"{"id": "f00d", "client": "launcher", "created_at": "2026-12-01T10:00:00+00:00",
            "last_used_at": "2026-12-02T10:00:00+00:00", "current": true}"#,
    )
    .unwrap();
    assert_eq!(session.id, "f00d");
    assert_eq!(session.client, "launcher");
    assert!(session.current);
}
