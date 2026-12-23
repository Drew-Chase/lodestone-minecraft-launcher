use super::covers;

#[test]
fn predicates_cover_the_releases_they_name() {
    for (range, minecraft, expected) in [
        (">=1.20", "1.20.1", true),
        (">=1.20 <1.21", "1.20.4", true),
        (">=1.20 <1.21", "1.21", false),
        ("1.20.x", "1.20.4", true),
        ("1.20.x", "1.21", false),
        ("~1.20.1", "1.20.4", true),
        ("~1.20.1", "1.21", false),
        ("~1.21", "1.21.4", true),
        ("^1.20.1", "1.21.4", true),
        ("^1.20.1", "26.1", false),
        ("1.20.1 | 1.21.4", "1.21.4", true),
        ("1.20.1 || 1.21.4", "1.21.3", false),
        ("*", "26.1", true),
        (">1.20.1", "1.20.1", false),
        ("<=1.21.4", "1.21.4", true),
        (">=26.1 <26.2", "26.1.2", true),
    ] {
        assert_eq!(covers(range, minecraft), Some(expected), "{range} against {minecraft}");
    }
}

#[test]
fn a_bare_version_is_only_that_version_as_fabric_reads_it() {
    assert_eq!(covers("1.20", "1.20"), Some(true));
    assert_eq!(covers("1.20", "1.20.1"), Some(false));
}

#[test]
fn a_bound_on_a_prerelease_keeps_the_release_on_its_side() {
    assert_eq!(covers(">=1.21-", "1.21"), Some(true));
    assert_eq!(covers(">=1.21-rc.1 <1.22-", "1.21.4"), Some(true));
    assert_eq!(covers(">=1.21 <1.22-", "1.22"), Some(false));
    assert_eq!(covers("1.21-rc.1", "1.21"), None);
}

#[test]
fn maven_intervals_cover_the_releases_between_their_brackets() {
    for (range, minecraft, expected) in [
        ("[1.20.1]", "1.20.1", true),
        ("[1.20.1]", "1.20.2", false),
        ("[1.20,1.21)", "1.20.4", true),
        ("[1.20,1.21)", "1.21", false),
        ("[1.20,)", "26.1", true),
        ("(,1.19)", "1.20", false),
        ("[1.19,1.20),[1.21,)", "1.21.4", true),
    ] {
        assert_eq!(covers(range, minecraft), Some(expected), "{range} against {minecraft}");
    }
}

#[test]
fn a_range_or_version_that_cannot_be_read_has_no_answer() {
    assert_eq!(covers("", "1.21"), None);
    assert_eq!(covers(">=banana", "1.21"), None);
    assert_eq!(covers("[1.20", "1.21"), None);
    assert_eq!(covers("1..2", "1.21"), None);
    assert_eq!(covers(">=1.20", "24w14a"), None);
    assert_eq!(covers(">=1.20", "1.21-rc1"), None);
}
