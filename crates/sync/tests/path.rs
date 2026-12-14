use super::*;

#[test]
fn ordinary_paths_pass() {
    for path in [
        "mods/sodium-0.6.jar",
        "mods/old.jar.disabled",
        "config/sub folder/x.toml",
        "config/ünïcödé.json",
    ] {
        assert_eq!(check(path), Ok(()), "{path}");
    }
}

#[test]
fn reserved_device_names_are_refused_in_any_case_and_with_extensions() {
    for path in [
        "config/CON",
        "config/con.txt",
        "config/Aux.json",
        "mods/nul.tar.gz",
        "config/COM1",
        "config/com9.log",
        "config/LPT5.txt",
        "config/prn/inner.txt",
        "config/con .txt",
    ] {
        assert_eq!(check(path), Err(Reason::ReservedName), "{path}");
    }
    for path in ["config/console.txt", "config/COM10", "config/LPT0", "config/icon.png", "config/auxiliary"] {
        assert_eq!(check(path), Ok(()), "{path}");
    }
}

#[test]
fn names_ending_in_a_dot_or_space_are_refused() {
    assert_eq!(check("config/name."), Err(Reason::TrailingDotOrSpace));
    assert_eq!(check("config/name "), Err(Reason::TrailingDotOrSpace));
    assert_eq!(check("config/folder./x.txt"), Err(Reason::TrailingDotOrSpace));
}

#[test]
fn control_characters_are_refused() {
    assert_eq!(check("config/a\u{1}b"), Err(Reason::ControlCharacter));
    assert_eq!(check("config/a\tb"), Err(Reason::ControlCharacter));
    assert_eq!(check("config/a\u{7f}b"), Err(Reason::ControlCharacter));
    assert_eq!(check("config/a\u{85}b"), Err(Reason::ControlCharacter));
}

#[test]
fn windows_forbidden_characters_are_refused() {
    for c in ['<', '>', ':', '"', '|', '?', '*', '\\'] {
        assert_eq!(check(&format!("config/a{c}b")), Err(Reason::ForbiddenCharacter), "{c}");
    }
}

#[test]
fn paths_over_512_bytes_are_refused() {
    let fits = format!("config/{}", "a".repeat(MAX_PATH_BYTES - "config/".len()));
    assert_eq!(fits.len(), MAX_PATH_BYTES);
    assert_eq!(check(&fits), Ok(()));
    let over = format!("{fits}b");
    assert_eq!(check(&over), Err(Reason::TooLong));
    // Bytes, not characters: 169 three-byte characters and the prefix are 514 bytes.
    let wide = format!("config/{}", "€".repeat(169));
    assert!(wide.len() > MAX_PATH_BYTES);
    assert_eq!(check(&wide), Err(Reason::TooLong));
}

#[test]
fn paths_that_differ_only_by_case_clash_in_pairs() {
    let clashes = case_clashes(["mods/A.jar", "mods/b.jar", "mods/a.jar", "config/X/y", "config/x/Y", "config/x/z"]);
    assert_eq!(clashes, vec![true, false, true, true, true, false]);
}

#[test]
fn reasons_serialise_in_snake_case() {
    let problem = Problem {
        path: "config/a".into(),
        reason: Reason::TrailingDotOrSpace,
    };
    assert_eq!(
        serde_json::to_value(&problem).expect("serialises"),
        serde_json::json!({"path": "config/a", "reason": "trailing_dot_or_space"})
    );
}
