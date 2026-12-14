//! Tests for `present_mode`. They exercise the pure choice, never this machine's environment or files.

use super::*;

#[test]
fn every_mode_but_automatic_has_its_iced_name_and_reads_back() {
    for mode in PRESENT_MODES {
        match mode.env_value() {
            Some(value) => assert_eq!(PresentMode::from_env_value(value), Some(mode)),
            None => assert_eq!(mode, PresentMode::Automatic),
        }
    }
    assert_eq!(PresentMode::from_env_value("MAILBOX"), Some(PresentMode::Mailbox), "iced reads any case");
    assert_eq!(PresentMode::from_env_value("no_vsync\n"), Some(PresentMode::NoVsync));
    assert_eq!(PresentMode::from_env_value("triple"), None);
}

#[test]
fn the_saved_names_match_the_iced_names() {
    for mode in PRESENT_MODES.into_iter().filter(|mode| *mode != PresentMode::Automatic) {
        let json = serde_json::to_string(&mode).expect("serializes");
        assert_eq!(json, format!("\"{}\"", mode.env_value().expect("named")));
    }
    assert_eq!(serde_json::to_string(&PresentMode::Automatic).expect("serializes"), "\"automatic\"");
}

#[test]
fn only_driver_dependent_modes_are_trials() {
    let risky: Vec<_> = PRESENT_MODES.into_iter().filter(|mode| !mode.always_supported()).collect();
    assert_eq!(risky, [PresentMode::FifoRelaxed, PresentMode::Mailbox, PresentMode::Immediate]);
}

#[test]
fn automatic_draws_with_vsync_or_with_mailbox_where_it_is_picked() {
    let plain = decide(PresentMode::Automatic, None, None, false);
    assert_eq!(plain.drawn, PresentMode::Vsync);
    assert_eq!(plain.variable(), None, "iced's own default is vsync");
    assert!(!plain.is_trial());

    let nvidia = decide(PresentMode::Automatic, None, None, true);
    assert_eq!(nvidia.drawn, PresentMode::Mailbox);
    assert_eq!(nvidia.variable(), Some("mailbox"));
    assert!(nvidia.is_trial(), "a mailbox that fails is caught too");
}

#[test]
fn a_chosen_mode_sets_the_variable() {
    let fifo = decide(PresentMode::Fifo, None, None, true);
    assert_eq!(fifo.drawn, PresentMode::Fifo);
    assert_eq!(fifo.variable(), Some("fifo"));
    assert!(!fifo.is_trial(), "every surface offers FIFO");

    let immediate = decide(PresentMode::Immediate, None, None, false);
    assert_eq!(immediate.variable(), Some("immediate"));
    assert!(immediate.is_trial());
    assert_eq!(immediate.automatic, PresentMode::Vsync);
}

#[test]
fn the_users_own_variable_wins_and_is_left_as_it_is() {
    let startup = decide(PresentMode::Immediate, Some("mailbox".to_owned()), Some(PresentMode::Immediate), false);
    assert_eq!(startup.overridden.as_deref(), Some("mailbox"));
    assert_eq!(startup.drawn, PresentMode::Mailbox);
    assert_eq!(startup.setting, PresentMode::Immediate, "the setting waits");
    assert_eq!(startup.fell_back, None);
    assert_eq!(startup.variable(), None);
    assert!(!startup.is_trial());

    let ignored = decide(PresentMode::Automatic, Some("triple".to_owned()), None, true);
    assert_eq!(ignored.drawn, PresentMode::Vsync, "iced falls back to vsync for a value it does not know");
}

#[test]
fn a_mode_that_never_opened_the_window_goes_back_to_automatic() {
    let startup = decide(PresentMode::Immediate, None, Some(PresentMode::Immediate), false);
    assert_eq!(startup.fell_back, Some(PresentMode::Immediate));
    assert_eq!(startup.setting, PresentMode::Automatic);
    assert_eq!(startup.drawn, PresentMode::Vsync);
    assert_eq!(startup.variable(), None);
}

#[test]
fn a_failed_mailbox_goes_back_to_vsync_since_automatic_may_pick_it() {
    let chosen = decide(PresentMode::Mailbox, None, Some(PresentMode::Mailbox), true);
    assert_eq!(chosen.fell_back, Some(PresentMode::Mailbox));
    assert_eq!(chosen.setting, PresentMode::Vsync);
    assert_eq!(chosen.variable(), Some("vsync"));

    let automatic = decide(PresentMode::Automatic, None, Some(PresentMode::Mailbox), true);
    assert_eq!(automatic.fell_back, Some(PresentMode::Mailbox));
    assert_eq!(automatic.setting, PresentMode::Vsync);
    assert!(!automatic.is_trial());
}

#[test]
fn a_marker_for_another_mode_or_a_safe_mode_changes_nothing() {
    let other = decide(PresentMode::FifoRelaxed, None, Some(PresentMode::Immediate), false);
    assert_eq!(other.fell_back, None);
    assert_eq!(other.setting, PresentMode::FifoRelaxed);

    let safe = decide(PresentMode::Fifo, None, Some(PresentMode::Fifo), false);
    assert_eq!(safe.fell_back, None);
    assert_eq!(safe.setting, PresentMode::Fifo);
}
