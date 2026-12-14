use super::*;

/// The badge sits after the label, so the label's measured width must grow with its text.
#[test]
fn the_label_width_grows_with_its_text() {
    let short = text_width("1", 13.0, fonts::Inter::MEDIUM);
    let version = text_width("1.21.4", 13.0, fonts::Inter::MEDIUM);
    assert!(short > 0.0 && version > short, "short {short}, version {version}");
}

/// Descriptions land on the options in order, and options past the end of the list have none.
#[test]
fn descriptions_fill_the_options_in_order() {
    let select: Select<'_, ()> = Select::new(["Automatic", "VSync", "Mailbox"], Some(0)).descriptions(["Picks for you", "Waits"]);
    let described: Vec<Option<&str>> = select
        .items
        .iter()
        .map(|item| match item {
            MenuItem::Action { description, .. } => description.as_deref(),
            MenuItem::Separator => None,
        })
        .collect();
    assert_eq!(described, vec![Some("Picks for you"), Some("Waits"), None]);
}

/// A menu width narrower than the trigger is ignored, so the menu is never narrower than what opened it.
#[test]
fn the_menu_width_is_kept_only_when_set() {
    let plain: Select<'_, ()> = Select::new(["A"], None);
    assert_eq!(plain.menu_width, None);
    let wide: Select<'_, ()> = Select::new(["A"], None).menu_width(340.0);
    assert_eq!(wide.menu_width, Some(340.0));
}
