use super::*;
use crate::app::cloud::link::LinkRole;

#[test]
fn one_job_runs_per_instance_and_cancel_reaches_it() {
    let mut cloud = Cloud::default();
    let flag = cloud.start_job("a").expect("the first job starts");
    assert!(cloud.start_job("a").is_none());
    assert!(cloud.start_job("b").is_some());
    assert!(cloud.busy("a"));
    cloud.cancel("a");
    assert!(flag.load(Ordering::SeqCst));
    cloud.end_job("a");
    assert!(!cloud.busy("a"));
    assert!(cloud.start_job("a").is_some());
}

#[test]
fn forgetting_a_link_drops_the_remote_copy_too() {
    let mut cloud = Cloud::default();
    cloud.set_links(vec![CloudLink::new("a".into(), 3, LinkRole::Owner, "Pack".into(), 1)]);
    assert_eq!(cloud.link("a").map(|link| link.cloud_id), Some(3));
    cloud.forget("a");
    assert!(cloud.link("a").is_none());
    assert!(cloud.remote("a").is_none());
}

#[test]
fn an_ended_session_reads_as_signed_out_and_a_known_code_has_its_own_line() {
    let ended = Error::Api {
        status: 401,
        code: ErrorCode::RefreshReused,
        retry_after: None,
        missing: Vec::new(),
        paths: Vec::new(),
        game: false,
    };
    assert_eq!(Failure::from_api(&ended), Failure::SignedOut);
    assert_eq!(Failure::from_token(TokenError::Unreachable), Failure::Unreachable);
    assert_ne!(api_text(&ErrorCode::PlanRequired), api_text(&ErrorCode::QuotaExceeded));
}
