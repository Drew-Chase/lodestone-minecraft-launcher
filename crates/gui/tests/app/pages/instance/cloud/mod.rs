use super::*;

#[test]
fn a_conflict_resolves_only_once_every_path_and_the_game_have_a_side() {
    let mut conflict = Conflict::new(vec!["mods/a.jar".into(), "config/b.toml".into()], true);
    assert!(conflict.resolution().is_none());
    conflict.picks.insert("mods/a.jar".into(), Side::Head);
    conflict.picks.insert("config/b.toml".into(), Side::Request);
    assert!(conflict.resolution().is_none());
    conflict.game_pick = Some(Side::Request);
    let resolution = conflict.resolution().unwrap();
    assert_eq!(resolution.files.len(), 2);
    assert_eq!(resolution.game, Some(Side::Request));
}

#[test]
fn a_conflict_without_the_game_sends_no_game_side() {
    let mut conflict = Conflict::new(vec!["mods/a.jar".into()], false);
    conflict.picks.insert("mods/a.jar".into(), Side::Head);
    conflict.game_pick = Some(Side::Head);
    assert_eq!(conflict.resolution().unwrap().game, None);
}

#[test]
fn form_edits_are_local_and_only_touch_an_open_form() {
    let mut state = State::default();
    state.apply(&Message::Title("ignored".into()));
    assert!(state.proposal().is_none());
    state.open_proposal(None);
    state.apply(&Message::Title("Add Sodium".into()));
    assert_eq!(state.proposal().unwrap().title, "Add Sodium");
    assert!(Message::Title(String::new()).is_local());
    assert!(!Message::Push.is_local());
    state.apply(&Message::CancelProposal);
    assert!(state.proposal().is_none());
}

#[test]
fn a_detail_for_another_request_is_dropped() {
    let mut state = State::default();
    state.open_detail(4);
    state.set_detail(5, Load::Failed("late".into()));
    assert_eq!(state.detail().unwrap().load, Load::Loading);
}

#[test]
fn showing_an_instance_starts_the_tab_over() {
    let mut state = State::default();
    state.set_job(Some(Job {
        label: "Pushing".into(),
        fraction: None,
    }));
    state.set_notice(Some("old".into()));
    state.show(Account::default(), None);
    assert!(!state.busy());
    assert!(state.link().is_none());
}
