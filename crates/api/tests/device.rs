use super::*;

fn code(interval: u64, expires_in: u64) -> DeviceCode {
    DeviceCode {
        device_code: "secret".into(),
        user_code: "ABCD-EFGH".into(),
        verification_uri: "https://lodestonelauncher.com/link".into(),
        verification_uri_complete: "https://lodestonelauncher.com/link?code=ABCD-EFGH".into(),
        expires_in,
        interval,
    }
}

#[test]
fn the_wait_is_the_interval_but_never_under_five_seconds() {
    let now = Instant::now();
    assert_eq!(DevicePoll::new(&code(5, 600), now).delay(), Duration::from_secs(5));
    assert_eq!(DevicePoll::new(&code(1, 600), now).delay(), Duration::from_secs(5));
    assert_eq!(DevicePoll::new(&code(0, 600), now).delay(), Duration::from_secs(5));
    assert_eq!(DevicePoll::new(&code(9, 600), now).delay(), Duration::from_secs(9));
}

#[test]
fn slow_down_adds_five_seconds_for_every_later_poll() {
    let mut poll = DevicePoll::new(&code(5, 600), Instant::now());
    poll.slow_down(None);
    assert_eq!(poll.delay(), Duration::from_secs(10));
    poll.slow_down(None);
    assert_eq!(poll.delay(), Duration::from_secs(15));
}

#[test]
fn slow_down_takes_retry_after_only_when_it_is_longer() {
    let mut poll = DevicePoll::new(&code(5, 600), Instant::now());
    poll.slow_down(Some(Duration::from_secs(5)));
    assert_eq!(poll.delay(), Duration::from_secs(10));
    poll.slow_down(Some(Duration::from_secs(30)));
    assert_eq!(poll.delay(), Duration::from_secs(30));
}

#[test]
fn the_code_expires_at_expires_in() {
    let started = Instant::now();
    let poll = DevicePoll::new(&code(5, 600), started);
    assert_eq!(poll.expires_at(), started + Duration::from_secs(600));
    assert!(!poll.expired(started));
    assert!(!poll.expired(started + Duration::from_secs(599)));
    assert!(poll.expired(started + Duration::from_secs(600)));
    assert!(poll.expired(started + Duration::from_secs(601)));
}
