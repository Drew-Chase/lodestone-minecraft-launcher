use super::*;
use crate::app::cloud::link::CloudLink;
use crate::app::pages::instance::cloud::Account;

fn detail(author: &str, status: &str, reviews: &str) -> Box<RequestDetail> {
    let json = format!(
        r#"{{"change_request": {{"id": 4, "title": "Add shaders", "description": null, "status": "{status}",
            "author": {{"username": "{author}"}}, "base_version_id": 1, "minecraft_version": "1.21.1", "loader": "fabric",
            "loader_version": null, "file_count": 1, "total_bytes": 1, "merged_version_id": null, "created_at": "x",
            "updated_at": "x", "closed_at": null, "merged_at": null}},
            "files": [], "stale": false, "diff": {{"base": {{"added": [], "changed": [], "removed": []}}, "head": null}},
            "comments": [], "reviews": {reviews}}}"#
    );
    Box::new(serde_json::from_str(&json).unwrap())
}

fn state(me: &str, role: LinkRole, detail: Box<RequestDetail>) -> State {
    let mut state = State::default();
    let account = Account {
        signed_in: true,
        username: Some(me.to_owned()),
    };
    state.show(account, Some(CloudLink::new("i".into(), 1, role, "Pack".into(), 0)));
    state.open_detail(4);
    state.set_detail(4, Load::Ready(detail));
    state
}

const ADA_APPROVED: &str =
    r#"[{"author": {"username": "Ada"}, "state": "approved", "body": null, "stale": true, "created_at": "x", "updated_at": "x"}]"#;

#[test]
fn owners_and_editors_review_requests_they_did_not_write_while_open() {
    assert!(state("Ada", LinkRole::Owner, detail("Grace", "open", "[]")).can_review());
    assert!(state("Alan", LinkRole::Editor, detail("Grace", "open", "[]")).can_review());
    assert!(!state("Grace", LinkRole::Editor, detail("Grace", "open", "[]")).can_review());
    assert!(!state("Linus", LinkRole::Viewer, detail("Grace", "open", "[]")).can_review());
    assert!(!state("Ada", LinkRole::Owner, detail("Grace", "closed", "[]")).can_review());
}

#[test]
fn the_account_finds_its_own_review_by_name() {
    let mine = state("Ada", LinkRole::Owner, detail("Grace", "open", ADA_APPROVED));
    let review = mine.my_review().unwrap();
    assert_eq!(review.state, ReviewState::Approved);
    assert!(review.stale);
    assert!(
        state("Alan", LinkRole::Editor, detail("Grace", "open", ADA_APPROVED))
            .my_review()
            .is_none()
    );
}

#[test]
fn the_list_line_names_only_the_counts_there_are() {
    assert_eq!(counts_line(ReviewCounts::default()), None);
    let line = counts_line(ReviewCounts {
        approved: 2,
        changes_requested: 0,
    })
    .unwrap();
    assert!(line.contains('2'));
    assert!(!line.contains('·'));
    let both = counts_line(ReviewCounts {
        approved: 1,
        changes_requested: 3,
    })
    .unwrap();
    assert!(both.contains('·'));
}

#[test]
fn review_messages_go_to_the_root() {
    assert!(!Message::Review(ReviewState::Approved).is_local());
    assert!(!Message::WithdrawReview.is_local());
}
