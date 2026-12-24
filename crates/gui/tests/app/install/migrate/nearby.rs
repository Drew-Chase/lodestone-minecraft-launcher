use super::*;

#[test]
fn a_patch_version_looks_back_through_its_own_line() {
    assert_eq!(earlier("26.4.2"), ["26.4.1", "26.4"]);
    assert_eq!(earlier("1.21.1"), ["1.21"]);
    assert!(earlier("26.4").is_empty(), "an earlier line is another version of the game");
    assert!(earlier("26w51a").is_empty());
    assert!(earlier("26.4.1-rc-1").is_empty());
}

#[test]
fn a_jar_that_already_runs_on_the_target_takes_no_test_build() {
    assert!(is_worth_taking(&Group::Declares, Some(Channel::Release)));
    assert!(is_worth_taking(&Group::Declares, None));
    assert!(!is_worth_taking(&Group::Declares, Some(Channel::Beta)));
    assert!(is_worth_taking(&Group::Blocked, Some(Channel::Beta)), "the only way it can move at all");
}
