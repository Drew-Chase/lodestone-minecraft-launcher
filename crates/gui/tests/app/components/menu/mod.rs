use super::*;

fn items() -> Vec<MenuItem> {
    vec![
        MenuItem::Action {
            label: String::from("Open"),
            icon: None,
            danger: false,
            description: None,
        },
        MenuItem::Separator,
        MenuItem::Action {
            label: String::from("Delete"),
            icon: None,
            danger: true,
            description: None,
        },
    ]
}

#[test]
fn heights_follow_the_spec() {
    let items = items();
    assert_eq!(items[0].height(), ROW_HEIGHT);
    assert_eq!(items[1].height(), SEPARATOR_HEIGHT);
}

// The two lines of a described row sit in order inside it, and it is taller than a plain row.
const _: () = assert!(DESCRIBED_ROW_HEIGHT > ROW_HEIGHT && DESCRIBED_LABEL_Y < DESCRIBED_TEXT_Y && DESCRIBED_TEXT_Y < DESCRIBED_ROW_HEIGHT);

/// A row with a description grows to fit its second line.
#[test]
fn a_described_row_takes_the_taller_height() {
    let described = MenuItem::Action {
        label: String::from("Mailbox"),
        icon: None,
        danger: false,
        description: Some(String::from("Newest frame each refresh")),
    };
    assert_eq!(described.height(), DESCRIBED_ROW_HEIGHT);
}

/// Descriptions are not searched: a query finds rows by their names only.
#[test]
fn a_query_does_not_match_descriptions() {
    let items = vec![MenuItem::Action {
        label: String::from("Mailbox"),
        icon: None,
        danger: false,
        description: Some(String::from("No tearing")),
    }];
    assert!(listed(&items, "tearing").is_empty());
    assert_eq!(listed(&items, "mail"), vec![0]);
}

#[test]
fn open_close_lifecycle() {
    let mut state = MenuState::new();
    assert!(state.is_closed());

    state.open();
    assert!(state.is_open());
    assert_eq!(state.open.target(), &1.0);

    state.close();
    assert_eq!(state.phase, Phase::Closing);
    assert_eq!(state.open.target(), &0.0);

    // Closing is idempotent; closed menus stay closed.
    state.close();
    assert_eq!(state.phase, Phase::Closing);
    state.phase = Phase::Closed;
    state.close();
    assert!(state.is_closed());
}

#[test]
fn a_closing_menu_unmounts_once_its_fade_has_run_out() {
    let mut state = MenuState::new();
    state.open();
    state.open.tick(std::time::Instant::now() + std::time::Duration::from_secs(1));
    state.close();
    assert!(state.open.is_animating(), "the fade out is still running");
    assert!(!state.finish_close(), "a menu that is still fading stays mounted");
    assert_eq!(state.phase, Phase::Closing);

    state.open.tick(std::time::Instant::now() + std::time::Duration::from_secs(2));
    assert!(state.finish_close(), "the menu unmounts when the fade ends");
    assert!(state.is_closed());
    assert!(!state.finish_close(), "a menu unmounts only once");
}

#[test]
fn selectability() {
    let items = items();
    assert!(items[0].is_selectable());
    assert!(!items[1].is_selectable());
}

#[test]
fn an_empty_query_lists_every_item() {
    assert_eq!(listed(&items(), ""), vec![0, 1, 2]);
}

#[test]
fn a_query_lists_only_matching_actions_ignoring_case() {
    assert_eq!(listed(&items(), "DEL"), vec![2]);
    assert_eq!(listed(&items(), "open"), vec![0]);
    assert!(listed(&items(), "zzz").is_empty(), "a query can match nothing");
}

#[test]
fn a_query_hides_the_separators() {
    let items = items();
    assert!(listed(&items, "e").iter().all(|&index| items[index].is_selectable()));
}

#[test]
fn opening_the_menu_clears_the_query() {
    let mut state = MenuState::new();
    state.query.insert("abc");
    state.open();
    assert!(state.query.is_empty());
}

fn trigger_at(x: f32, y: f32) -> Anchor {
    Anchor {
        origin: Point::new(x, y),
        trigger_height: 36.0,
        width: 200.0,
        gap: GAP,
    }
}

#[test]
fn a_menu_opens_below_its_trigger_when_there_is_room() {
    let placed = place(trigger_at(100.0, 100.0), Size::new(800.0, 600.0), 120.0);
    assert!(placed.below);
    assert_eq!(placed.position, Point::new(100.0, 100.0 + 36.0 + GAP));
    assert_eq!(placed.size, Size::new(200.0, 120.0));
}

#[test]
fn a_menu_flips_above_its_trigger_near_the_bottom_edge() {
    let placed = place(trigger_at(100.0, 520.0), Size::new(800.0, 600.0), 200.0);
    assert!(!placed.below);
    assert_eq!(
        placed.position.y + placed.size.height,
        520.0 - GAP,
        "the menu ends a gap above the trigger"
    );
}

#[test]
fn a_menu_shifts_left_at_the_right_edge_and_keeps_its_width() {
    let placed = place(trigger_at(760.0, 100.0), Size::new(800.0, 600.0), 120.0);
    assert_eq!(placed.size.width, 200.0);
    assert_eq!(placed.position.x, 800.0 - SCREEN_MARGIN - 200.0);
}

#[test]
fn a_context_menu_opens_at_the_pointer_with_no_gap() {
    let pointer = Anchor {
        origin: Point::new(300.0, 200.0),
        trigger_height: 0.0,
        width: 200.0,
        gap: 0.0,
    };
    let placed = place(pointer, Size::new(800.0, 600.0), 120.0);
    assert_eq!(placed.position, Point::new(300.0, 200.0));
}

#[test]
fn a_menu_taller_than_the_room_is_capped_so_it_scrolls() {
    let placed = place(trigger_at(100.0, 100.0), Size::new(800.0, 600.0), 900.0);
    assert!(placed.size.height <= MAX_MENU_HEIGHT);
}

#[test]
fn a_menu_that_fits_below_opens_below_even_with_more_room_above() {
    // 400px above the trigger, 158px below it: a 120px menu still fits below.
    let placed = place(trigger_at(100.0, 400.0), Size::new(800.0, 600.0), 120.0);
    assert!(placed.below);
    assert_eq!(placed.size.height, 120.0);
}

#[test]
fn a_menu_that_fits_neither_side_takes_the_roomier_one_and_stays_inside() {
    let window = Size::new(800.0, 400.0);
    let placed = place(trigger_at(100.0, 250.0), window, 300.0);
    assert!(!placed.below, "250px above beats 108px below");
    assert!(placed.position.y >= SCREEN_MARGIN);
    assert!(placed.position.y + placed.size.height <= 250.0 - GAP);
}

#[test]
fn a_menu_keeps_a_margin_from_the_left_edge() {
    let placed = place(trigger_at(-20.0, 100.0), Size::new(800.0, 600.0), 120.0);
    assert_eq!(placed.position.x, SCREEN_MARGIN);
}
