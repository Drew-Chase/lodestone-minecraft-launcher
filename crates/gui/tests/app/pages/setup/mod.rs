//! Tests for `pages/setup/mod.rs`: the order of the steps, and the moves the wizard makes between them.

use super::*;

#[test]
fn the_steps_run_in_order_from_sign_in_to_done() {
    let mut step = Step::SignIn;
    let mut order = vec![step];
    while step != Step::Done {
        step = step.next();
        order.push(step);
    }
    assert_eq!(order, [Step::SignIn, Step::Folders, Step::Import, Step::Discover, Step::Done]);
}

#[test]
fn back_undoes_next_and_the_sign_in_is_its_own_previous_step() {
    assert_eq!(Step::SignIn.prev(), Step::SignIn);
    for step in [Step::Folders, Step::Import, Step::Discover] {
        assert_eq!(step.next().prev(), step);
    }
    assert_eq!(Step::Done.prev(), Step::Discover);
}

#[test]
fn the_stepper_index_counts_the_listed_steps_and_done_lies_past_them() {
    assert_eq!(Step::SignIn.index(), 0);
    assert_eq!(Step::Discover.index(), 3);
    assert_eq!(Step::Done.index(), Step::LISTED.len());
}

#[test]
fn next_and_back_move_the_wizard_and_skip_and_finish_leave_it_in_place() {
    let mut setup = Setup::default();
    setup.update(Message::Next);
    assert_eq!(setup.step(), Step::Folders);
    setup.update(Message::Back);
    assert_eq!(setup.step(), Step::SignIn);
    setup.update(Message::Skip);
    setup.update(Message::Finish);
    assert_eq!(setup.step(), Step::SignIn);
}

/// A wizard on its Import step whose picker lists one instance, checked when `checked`.
fn on_import(checked: bool) -> Setup {
    use crate::app::import::launcher::{Instance, Launcher, Pick, Scan};
    use crate::app::import::launcher_picker::Message as PickerMessage;

    let mut setup = Setup::default();
    setup.update(Message::Next);
    setup.update(Message::Next);
    assert_eq!(setup.step(), Step::Import);
    let source = "/prism/Alpha".to_string();
    let _ = setup.launchers_mut().update(PickerMessage::Scanned(vec![Scan {
        launcher: Launcher::Prism,
        folder: None,
        instances: vec![Instance {
            launcher: Launcher::Prism,
            source: source.clone(),
            name: "Alpha".to_string(),
            summary: Ok("1.21.1 · VANILLA".to_string()),
        }],
        error: None,
    }]));
    if checked {
        let _ = setup.launchers_mut().update(PickerMessage::ToggleInstance(Pick {
            launcher: Launcher::Prism,
            source,
        }));
    }
    setup
}

#[test]
fn next_on_the_import_step_is_always_next_whatever_is_checked() {
    for checked in [false, true] {
        let setup = on_import(checked);
        assert!(
            matches!(setup.next_message(), Message::Next),
            "the step can be left with instances checked: {checked}"
        );
    }
    let mut done = Setup::default();
    for _ in 0..4 {
        done.update(Message::Next);
    }
    assert!(matches!(done.next_message(), Message::Finish));
}

#[test]
fn the_import_button_shows_only_while_instances_are_checked_and_waits_for_a_read() {
    assert_eq!(on_import(false).import_button(), None);
    let mut setup = on_import(true);
    assert_eq!(setup.import_button(), Some(("Import 1".to_string(), true)));
    setup.set_importing(true);
    assert_eq!(
        setup.import_button(),
        Some(("Import 1".to_string(), false)),
        "it waits while the instances are read"
    );
    setup.update(Message::Next);
    assert_eq!(setup.import_button(), None, "no other step has it");
}
