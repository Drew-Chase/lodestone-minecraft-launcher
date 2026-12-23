//! Tests for `lookup.rs`: the ways a pack writes a build, and which build counts as the newest.

use super::*;

fn build(version: &str, stable: bool) -> LoaderVersion {
    LoaderVersion::new(version, None, stable)
}

#[test]
fn a_name_loses_what_is_written_around_its_build() {
    assert_eq!(normalise("forge", "1.20.1", "forge-47.2.0"), "47.2.0");
    assert_eq!(
        normalise("forge", "1.20.1", "Forge-47.2.0"),
        "47.2.0",
        "the loader's name is matched whatever its case"
    );
    assert_eq!(normalise("forge", "1.20.1", "1.20.1-forge-47.2.0"), "1.20.1-47.2.0");
    assert_eq!(normalise("neoforge", "1.21.1", "neoforge-21.1.77"), "21.1.77");
    assert_eq!(normalise("neoforge", "1.20.1", "1.20.1-neoforge-47.1.106"), "1.20.1-47.1.106");
    assert_eq!(
        normalise("forge", "1.21.1", "1.21.1-52.1.0:universal"),
        "1.21.1-52.1.0",
        "a classifier is not part of the version"
    );
    assert_eq!(normalise("forge", "1.20.1", "  1.20.1-47.2.0 "), "1.20.1-47.2.0");
}

#[test]
fn a_plain_name_is_left_as_it_is() {
    assert_eq!(normalise("forge", "1.7.10", "1.7.10-10.13.4.1614-1.7.10"), "1.7.10-10.13.4.1614-1.7.10");
    assert_eq!(normalise("fabric", "1.20.1", "0.16.10"), "0.16.10");
    assert_eq!(
        normalise("forge", "1.20.1", "forgery-1"),
        "forgery-1",
        "only the loader's name followed by a dash is cut"
    );
    assert_eq!(
        normalise("neoforge", "1.20.1", "forge-47.1.3"),
        "forge-47.1.3",
        "another loader's name is not this one's"
    );
}

#[test]
fn latest_and_recommended_are_words_and_a_number_is_not() {
    assert_eq!(Named::of("latest"), Some(Named::Latest));
    assert_eq!(Named::of(" Recommended "), Some(Named::Recommended));
    assert_eq!(Named::of("47.2.0"), None);
    assert_eq!(Named::of(""), None);
}

#[test]
fn versions_order_by_their_numbers_and_not_as_text() {
    assert_eq!(compare("47.10.0", "47.9.3"), Ordering::Greater);
    assert_eq!(compare("1.20.1-47.2.0", "1.20.1-47.2.0"), Ordering::Equal);
    assert_eq!(compare("14.23.5.2847", "14.23.5.2860"), Ordering::Less);
    assert_eq!(compare("0.16.9", "0.16.10"), Ordering::Less);
}

#[test]
fn the_newest_build_is_the_highest_release_wherever_it_is_listed() {
    let builds = [
        build("1.20.1-47.4.10", true),
        build("1.20.1-47.0.1", true),
        build("1.20.1-47.10.0", true),
        build("1.20.1-47.9.0", true),
    ];
    assert_eq!(newest(&builds).map(|build| build.version.as_str()), Some("1.20.1-47.10.0"));
}

#[test]
fn a_release_is_newer_than_any_build_that_is_not_one() {
    let builds = [build("21.1.100", true), build("21.1.200-beta", false)];
    assert_eq!(newest(&builds).map(|build| build.version.as_str()), Some("21.1.100"));
    let only_betas = [build("26.4.0.3-beta", false), build("26.4.0.16-beta", false)];
    assert_eq!(newest(&only_betas).map(|build| build.version.as_str()), Some("26.4.0.16-beta"));
    assert!(newest(&[]).is_none());
}

#[test]
fn a_tag_is_cut_off_a_build_that_is_not_a_release() {
    assert_eq!(untagged("26.4.0.16-beta"), "26.4.0.16");
    assert_eq!(untagged("26.1.0.0-alpha.1+snapshot-1"), "26.1.0.0");
    assert_eq!(untagged("21.1.95"), "21.1.95");
}
