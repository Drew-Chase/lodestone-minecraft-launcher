use std::path::Path;

use super::*;

fn stored() -> Stored {
    serde_json::from_str(
        r#"{"refresh_token": "refresh", "device": {"id": 3, "name": "Desk"},
            "user": {"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": "Alex",
                     "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"}}"#,
    )
    .unwrap()
}

#[test]
fn each_config_folder_has_its_own_entry() {
    let installed = user_for(Path::new("/home/a/.config/lodestone"));
    let dev = user_for(Path::new("/work/target/dev-env/config"));
    assert_ne!(installed, dev);
    assert_eq!(installed, user_for(Path::new("/home/a/.config/lodestone")));
    assert!(installed.starts_with("session:"));
    assert_eq!(installed.len(), "session:".len() + 16);
}

#[test]
fn the_entry_round_trips_and_stays_small() {
    let stored = stored();
    let text = encode(&stored);
    assert_eq!(decode(&text).unwrap(), stored);
    // Windows' Credential Manager holds at most 2560 bytes.
    assert!(text.len() < 1024, "{} bytes", text.len());
}

#[test]
fn an_unreadable_entry_is_an_error_not_a_session() {
    assert!(matches!(decode("not json"), Err(KeyringError::Unreadable(_))));
}

#[test]
fn the_token_never_reaches_a_log() {
    assert!(!format!("{:?}", stored()).contains("refresh\""));
    assert!(format!("{:?}", stored()).contains("<redacted>"));
}
