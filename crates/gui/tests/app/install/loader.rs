//! Tests for `install/loader.rs`: what the install says when a loader lists no build by the name a pack gives.

use super::*;

#[test]
fn a_missing_build_names_the_newest_one_the_loader_lists_for_the_version() {
    let message = unavailable("forge", "1.20.1-47.9.9", "1.20.1", Some("1.20.1-47.4.10"));
    assert_eq!(
        message,
        "forge 1.20.1-47.9.9 is not available for Minecraft 1.20.1. The newest forge build for it is 1.20.1-47.4.10."
    );
}

#[test]
fn a_version_the_loader_has_no_build_for_says_so() {
    let message = unavailable("neoforge", "21.1.77", "1.26.1", None);
    assert_eq!(message, "neoforge has no build for Minecraft 1.26.1, so 21.1.77 cannot be installed.");
}
