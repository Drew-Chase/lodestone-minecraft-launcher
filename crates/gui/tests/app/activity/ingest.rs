use std::path::Path;

use super::*;
use crate::app::activity::event::Event;
use crate::app::activity::resolve::Nested;

fn event(sources: &[&str], target: &str, count: i64) -> Event {
    Event {
        sources: sources.iter().map(|source| (*source).to_owned()).collect(),
        kind: "file".to_owned(),
        operation: "read".to_owned(),
        target: target.to_owned(),
        count,
        first: 100,
        last: 200,
    }
}

fn resolver() -> Resolver {
    Resolver::new(
        vec![
            ModJar {
                file_name: "lib.jar".to_owned(),
                id: Some("lib".to_owned()),
            },
            ModJar {
                file_name: "app.jar".to_owned(),
                id: Some("app".to_owned()),
            },
        ],
        vec![Nested {
            outer: 1,
            file_name: "app-core.jar".to_owned(),
            id: Some("app-core".to_owned()),
        }],
    )
}

#[test]
fn the_run_is_read_from_the_log_name() {
    assert_eq!(run_of(Path::new("/x/1700000000000.jsonl")), Some(1_700_000_000_000));
    assert_eq!(run_of(Path::new("/x/notes.jsonl")), None);
}

#[test]
fn the_maker_gets_a_row_and_each_caller_one_through_it() {
    let log = Log {
        events: vec![event(&["file:/i/mods/lib.jar", "file:/i/mods/app.jar"], "/x", 3)],
        statuses: Vec::new(),
    };
    let rows = rows(&log, &resolver(), "inst", 7);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].mod_key.as_str(), rows[0].via.as_str(), rows[0].count), ("lib", "", 3));
    assert_eq!((rows[1].mod_key.as_str(), rows[1].via.as_str()), ("app", "lib"));
    assert!(rows.iter().all(|row| row.run == 7 && row.instance == "inst"));
}

#[test]
fn a_mod_named_twice_through_its_own_nested_jar_counts_once() {
    let log = Log {
        events: vec![event(&["file:/i/.fabric/processedMods/app-core.jar", "file:/i/mods/app.jar"], "/x", 1)],
        statuses: Vec::new(),
    };
    let rows = rows(&log, &resolver(), "inst", 7);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].mod_key, "app");
}

#[test]
fn stacks_that_resolve_alike_merge_their_counts() {
    let log = Log {
        events: vec![
            event(&["file:/i/mods/app.jar"], "/x", 2),
            event(&["file:/i/.fabric/processedMods/app-core.jar"], "/x", 5),
        ],
        statuses: Vec::new(),
    };
    let rows = rows(&log, &resolver(), "inst", 7);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].count, 7);
}

#[test]
fn a_log_reads_end_to_end_from_disk() {
    let dir = std::env::temp_dir().join(format!("lodestone-ingest-{}", std::process::id()));
    let mods = dir.join("mods");
    std::fs::create_dir_all(&mods).expect("the folders are made");
    let log = dir.join("1700000000000.jsonl");
    std::fs::write(
        &log,
        r#"{"status":"started","detail":"21","at":1}
{"src":["file:/i/mods/gone.jar"],"kind":"network","op":"resolve","target":"example.org","count":1,"first":1,"last":2}
"#,
    )
    .expect("the log is written");
    let rows = read(&log, "inst", &mods).expect("the log reads");
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].mod_key.as_str(), rows[0].jar.as_str()), ("gone", "gone.jar"));
    assert_eq!(rows[0].run, 1_700_000_000_000);
    let _ = std::fs::remove_dir_all(dir);
}
