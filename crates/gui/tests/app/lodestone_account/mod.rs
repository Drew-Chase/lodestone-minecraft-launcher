use std::time::{Duration, Instant};

use lodestone_api::model::DeviceCode;
use lodestone_api::{DevicePoll, ErrorCode};

use super::*;

const PAGE: &str = "https://lodestonelauncher.com/dashboard/devices";

fn code() -> DeviceCode {
    DeviceCode {
        device_code: "secret".into(),
        user_code: "ABCD-EFGH".into(),
        verification_uri: "https://lodestonelauncher.com/link".into(),
        verification_uri_complete: "https://lodestonelauncher.com/link?code=ABCD-EFGH".into(),
        expires_in: 600,
        interval: 5,
    }
}

fn grant() -> DeviceGrant {
    serde_json::from_str(
        r#"{"access_token": "access", "token_type": "Bearer", "expires_in": 900, "refresh_token": "refresh",
            "user": {"id": 1, "email": "a@example.com", "email_verified": true, "display_name": null, "username": "Alex",
                     "presence_hidden": false, "created_at": "2026-11-05T12:00:00+00:00"},
            "device": {"id": 3, "name": "Desk"}}"#,
    )
    .unwrap()
}

fn refused(code: ErrorCode) -> Answer {
    Answer::Refused { code, retry_after: None }
}

fn prompt() -> Prompt {
    Prompt::of(&code())
}

/// An account whose sign-in has started, and whose generation the next report must carry.
fn starting() -> (LodestoneAccount, u64) {
    let mut account = LodestoneAccount::default();
    let _ = account.update(Message::Action(Action::SignIn));
    let generation = account.generation;
    (account, generation)
}

#[test]
fn a_pending_poll_waits_the_same_delay() {
    let now = Instant::now();
    let mut poll = DevicePoll::new(&code(), now);
    assert_eq!(next_step(&mut poll, refused(ErrorCode::AuthorizationPending), now, PAGE), Step::Wait);
    assert_eq!(poll.delay(), Duration::from_secs(5));
}

#[test]
fn slow_down_backs_off_and_keeps_polling() {
    let now = Instant::now();
    let mut poll = DevicePoll::new(&code(), now);
    assert_eq!(next_step(&mut poll, refused(ErrorCode::SlowDown), now, PAGE), Step::Wait);
    assert_eq!(poll.delay(), Duration::from_secs(10));
    let longer = Answer::Refused {
        code: ErrorCode::SlowDown,
        retry_after: Some(Duration::from_secs(30)),
    };
    assert_eq!(next_step(&mut poll, longer, now, PAGE), Step::Wait);
    assert_eq!(poll.delay(), Duration::from_secs(30));
}

#[test]
fn an_unreachable_api_waits_the_current_delay_again() {
    let now = Instant::now();
    let mut poll = DevicePoll::new(&code(), now);
    assert_eq!(next_step(&mut poll, Answer::Unreachable, now, PAGE), Step::Wait);
    assert_eq!(poll.delay(), Duration::from_secs(5));
}

#[test]
fn denied_expired_and_device_limit_end_the_sign_in() {
    let now = Instant::now();
    let mut poll = DevicePoll::new(&code(), now);
    assert_eq!(
        next_step(&mut poll, refused(ErrorCode::AccessDenied), now, PAGE),
        Step::Fail(Failure::Denied)
    );
    assert_eq!(
        next_step(&mut poll, refused(ErrorCode::ExpiredToken), now, PAGE),
        Step::Fail(Failure::Expired)
    );
    assert_eq!(
        next_step(&mut poll, refused(ErrorCode::DeviceLimitReached), now, PAGE),
        Step::Fail(Failure::DeviceLimit {
            devices_page: PAGE.to_owned()
        })
    );
    assert_eq!(
        next_step(&mut poll, refused(ErrorCode::InvalidDeviceCode), now, PAGE),
        Step::Fail(Failure::Other("invalid_device_code".to_owned()))
    );
    assert_eq!(
        next_step(&mut poll, Answer::Unreadable("bad json".into()), now, PAGE),
        Step::Fail(Failure::Other("bad json".to_owned()))
    );
}

#[test]
fn a_pending_or_unreachable_poll_fails_once_the_code_has_expired() {
    let started = Instant::now();
    let mut poll = DevicePoll::new(&code(), started);
    let late = started + Duration::from_secs(600);
    assert_eq!(
        next_step(&mut poll, refused(ErrorCode::AuthorizationPending), late, PAGE),
        Step::Fail(Failure::Expired)
    );
    assert_eq!(next_step(&mut poll, Answer::Unreachable, late, PAGE), Step::Fail(Failure::Expired));
}

#[test]
fn an_approved_poll_is_done() {
    let now = Instant::now();
    let mut poll = DevicePoll::new(&code(), now);
    assert_eq!(
        next_step(&mut poll, Answer::Granted(Box::new(grant())), now, PAGE),
        Step::Done(Box::new(grant()))
    );
}

#[test]
fn the_wait_stops_at_the_code_expiry() {
    let started = Instant::now();
    let poll = DevicePoll::new(&code(), started);
    assert_eq!(wait_before_poll(&poll, started), Some(Duration::from_secs(5)));
    assert_eq!(wait_before_poll(&poll, started + Duration::from_secs(598)), Some(Duration::from_secs(2)));
    assert_eq!(wait_before_poll(&poll, started + Duration::from_secs(600)), None);
}

#[test]
fn sign_in_starts_then_shows_the_code() {
    let (mut account, generation) = starting();
    assert_eq!(account.state(), &State::Starting);
    assert!(account.running.is_some());
    let _ = account.update(Message::Prompt {
        generation,
        prompt: prompt(),
    });
    assert_eq!(
        account.state(),
        &State::Waiting {
            user_code: "ABCD-EFGH".into(),
            verification_uri: "https://lodestonelauncher.com/link".into(),
            verification_uri_complete: "https://lodestonelauncher.com/link?code=ABCD-EFGH".into(),
        }
    );
}

#[test]
fn an_approval_signs_in_with_the_user_and_the_device() {
    let (mut account, generation) = starting();
    let _ = account.update(Message::Finished {
        generation,
        result: Ok(Box::new(grant())),
    });
    let State::SignedIn { user, device } = account.state() else {
        panic!("not signed in: {:?}", account.state());
    };
    assert_eq!(user.username.as_deref(), Some("Alex"));
    assert_eq!(device.id, 3);
    assert!(account.running.is_none());
}

#[test]
fn a_failure_is_kept_and_try_again_starts_over() {
    let (mut account, generation) = starting();
    let _ = account.update(Message::Finished {
        generation,
        result: Err(Failure::Denied),
    });
    assert_eq!(account.state(), &State::Failed(Failure::Denied));
    let _ = account.update(Message::Action(Action::SignIn));
    assert_eq!(account.state(), &State::Starting);
    assert_ne!(account.generation, generation);
}

#[test]
fn cancel_signs_out_and_drops_what_the_old_sign_in_reports() {
    let (mut account, generation) = starting();
    let _ = account.update(Message::Prompt {
        generation,
        prompt: prompt(),
    });
    let _ = account.update(Message::Action(Action::Cancel));
    assert_eq!(account.state(), &State::SignedOut);
    assert!(account.running.is_none());
    let _ = account.update(Message::Finished {
        generation,
        result: Ok(Box::new(grant())),
    });
    assert_eq!(account.state(), &State::SignedOut);
    let _ = account.update(Message::Prompt {
        generation,
        prompt: prompt(),
    });
    assert_eq!(account.state(), &State::SignedOut);
}

#[test]
fn sign_out_forgets_the_session_at_once() {
    let (mut account, generation) = starting();
    let _ = account.update(Message::Finished {
        generation,
        result: Ok(Box::new(grant())),
    });
    let _ = account.update(Message::Action(Action::SignOut));
    assert_eq!(account.state(), &State::SignedOut);
}

#[test]
fn sign_in_does_nothing_while_one_runs_or_an_account_is_signed_in() {
    let (mut account, generation) = starting();
    let _ = account.update(Message::Action(Action::SignIn));
    assert_eq!(account.generation, generation);
    let _ = account.update(Message::Finished {
        generation,
        result: Ok(Box::new(grant())),
    });
    let _ = account.update(Message::Action(Action::SignIn));
    assert!(matches!(account.state(), State::SignedIn { .. }));
}

#[test]
fn the_device_is_named_after_the_computer_or_lodestone() {
    let info = device_info(Some("  Desk\u{7}  ".into()));
    assert_eq!(info.name, "Desk");
    assert_eq!(info.os, std::env::consts::OS);
    assert_eq!(info.app_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(device_info(None).name, "Lodestone");
    assert_eq!(device_info(Some("   ".into())).name, "Lodestone");
    assert_eq!(device_info(Some("x".repeat(100))).name.chars().count(), 64);
}

#[test]
fn the_devices_page_is_on_the_website_that_approves_the_code() {
    assert_eq!(
        devices_page("http://localhost:3000/link", "http://localhost:8000/api"),
        "http://localhost:3000/dashboard/devices"
    );
    assert_eq!(
        devices_page("not a url", "https://lodestonelauncher.com/api"),
        "https://lodestonelauncher.com/dashboard/devices"
    );
    assert_eq!(devices_page("", "file:///etc"), "https://lodestonelauncher.com/dashboard/devices");
}

#[test]
fn only_web_addresses_have_an_origin() {
    assert_eq!(web_origin("https://example.com/link?code=A"), Some("https://example.com"));
    assert_eq!(web_origin("http://localhost:8000"), Some("http://localhost:8000"));
    assert_eq!(web_origin("file:///etc/passwd"), None);
    assert_eq!(web_origin("https:///path"), None);
    assert_eq!(web_origin("javascript:alert(1)"), None);
}

#[test]
fn sign_out_leaves_a_sign_in_under_way_alone() {
    let (mut account, generation) = starting();
    let _ = account.update(Message::Prompt {
        generation,
        prompt: prompt(),
    });
    let _ = account.update(Message::Action(Action::SignOut));
    assert!(matches!(account.state(), State::Waiting { .. }));
}

fn stored() -> Stored {
    let grant = grant();
    Stored {
        refresh_token: grant.session.refresh_token,
        user: grant.session.user,
        device: grant.device,
    }
}

#[test]
fn a_kept_session_shows_the_account_at_once() {
    let mut account = LodestoneAccount::default();
    let _ = account.update(Message::Restored(Ok(Some(Box::new(stored())))));
    let State::SignedIn { user, device } = account.state() else {
        panic!("not signed in: {:?}", account.state());
    };
    assert_eq!(user.username.as_deref(), Some("Alex"));
    assert_eq!(device.id, 3);
    assert!(!account.keyring_unavailable());
}

#[test]
fn a_kept_session_the_api_ended_asks_for_a_new_sign_in() {
    let mut account = LodestoneAccount::default();
    let _ = account.update(Message::Restored(Ok(Some(Box::new(stored())))));
    let _ = account.update(Message::Validated(Err(TokenError::SignedOut)));
    assert_eq!(account.state(), &State::Failed(Failure::SessionEnded));
}

#[test]
fn an_unreachable_api_keeps_the_kept_session() {
    let mut account = LodestoneAccount::default();
    let _ = account.update(Message::Restored(Ok(Some(Box::new(stored())))));
    let _ = account.update(Message::Validated(Err(TokenError::Unreachable)));
    assert!(matches!(account.state(), State::SignedIn { .. }));
}

#[test]
fn a_kept_session_does_not_replace_a_sign_in_under_way() {
    let (mut account, _) = starting();
    let _ = account.update(Message::Restored(Ok(Some(Box::new(stored())))));
    assert_eq!(account.state(), &State::Starting);
}

#[test]
fn no_keyring_is_noted_and_signs_nobody_in() {
    let mut account = LodestoneAccount::default();
    let _ = account.update(Message::Restored(Err(KeyringError::Unavailable("no service".into()))));
    assert_eq!(account.state(), &State::SignedOut);
    assert!(account.keyring_unavailable());
    let _ = account.update(Message::Kept(Ok(())));
    assert!(!account.keyring_unavailable());
}

#[test]
fn a_session_ended_by_a_job_signs_out_only_a_signed_in_account() {
    let mut account = LodestoneAccount::default();
    let _ = account.update(Message::SessionEnded);
    assert_eq!(account.state(), &State::SignedOut);
    let _ = account.update(Message::Restored(Ok(Some(Box::new(stored())))));
    let _ = account.update(Message::SessionEnded);
    assert_eq!(account.state(), &State::Failed(Failure::SessionEnded));
}

#[test]
fn clear_signs_out_whatever_the_state() {
    let (mut account, generation) = starting();
    let _ = account.clear();
    assert_eq!(account.state(), &State::SignedOut);
    assert_ne!(account.generation, generation);
}
