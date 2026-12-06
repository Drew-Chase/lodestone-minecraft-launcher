use super::*;

const LOG: &str = r#"{"status":"started","detail":"21.0.2 Eclipse Adoptium","at":1}
{"src":["file:/i/mods/a.jar"],"kind":"file","op":"read","target":"/x","count":1,"first":10,"last":10}
{"src":["file:/i/mods/a.jar"],"kind":"network","op":"connect","target":"h:1","count":1,"first":11,"last":11}
{"src":["file:/i/mods/a.jar"],"kind":"file","op":"read","target":"/x","count":4,"first":10,"last":40}
{"src":["file:/i/mo
"#;

#[test]
fn a_later_line_replaces_the_totals_of_the_same_access() {
    let log = parse(LOG.as_bytes());
    assert_eq!(log.events.len(), 2);
    let read = &log.events[0];
    assert_eq!((read.kind.as_str(), read.target.as_str(), read.count, read.last), ("file", "/x", 4, 40));
    assert_eq!(log.events[1].operation, "connect");
}

#[test]
fn status_lines_are_kept_apart_and_a_half_line_is_skipped() {
    let log = parse(LOG.as_bytes());
    assert_eq!(
        log.statuses,
        vec![Status {
            status: "started".to_owned(),
            detail: "21.0.2 Eclipse Adoptium".to_owned(),
        }]
    );
}

#[test]
fn the_same_target_from_other_mods_is_another_access() {
    let text = r#"{"src":["a"],"kind":"file","op":"read","target":"/x","count":1,"first":1,"last":1}
{"src":["b","a"],"kind":"file","op":"read","target":"/x","count":2,"first":1,"last":1}"#;
    assert_eq!(parse(text.as_bytes()).events.len(), 2);
}
