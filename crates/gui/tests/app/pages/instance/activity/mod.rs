use std::path::Path;

use super::*;
use crate::app::activity::risk::{Context, assess};

fn scored(run: i64, kind: &str, operation: &str, target: &str, count: i64) -> Scored {
    let context = Context::new(Path::new("/g/i"), Path::new("/g"));
    Scored {
        row: ActivityRow {
            instance: "i".to_owned(),
            run,
            mod_key: "m".to_owned(),
            jar: "m.jar".to_owned(),
            via: String::new(),
            kind: kind.to_owned(),
            operation: operation.to_owned(),
            target: target.to_owned(),
            count,
            first_at: run,
            last_at: run + 1,
        },
        assessment: assess(kind, operation, target, &context),
    }
}

fn loaded() -> AccessLog {
    let mut log = AccessLog::new("Mod".to_owned(), "m".to_owned(), true, true);
    log.set_data(Ok(LogData {
        rows: vec![
            scored(2, "file", "read", "/g/i/config/m.json", 3),
            scored(1, "file", "read", "/g/i/config/m.json", 4),
            scored(1, "network", "request", "https://discord.com/api/webhooks/1/x", 1),
            scored(2, "file", "read", "/home/p/notes.txt", 1),
        ],
        runs: vec![2, 1],
    }));
    log
}

#[test]
fn every_run_merges_an_access_and_the_riskiest_leads() {
    let log = loaded();
    let entries = log.entries();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].target, "https://discord.com/api/webhooks/1/x");
    let config = entries
        .iter()
        .find(|entry| entry.target.ends_with("m.json"))
        .expect("the config read is listed");
    assert_eq!((config.count, config.first_at, config.last_at), (7, 1, 3));
}

#[test]
fn one_run_shows_only_its_own_counts() {
    let mut log = loaded();
    log.update(&LogMessage::Run(Some(2)));
    assert_eq!(log.entries().len(), 2);
    let config = log.entries().iter().find(|entry| entry.target.ends_with("m.json")).expect("listed");
    assert_eq!(config.count, 3);
}

#[test]
fn the_filters_narrow_by_kind_risk_and_text() {
    let mut log = loaded();
    log.update(&LogMessage::Kind(Some(Kind::Network)));
    assert_eq!(log.entries().len(), 1);
    log.update(&LogMessage::Kind(None));
    log.update(&LogMessage::Risk(RiskFilter::MediumUp));
    assert_eq!(log.entries().len(), 2);
    log.update(&LogMessage::Risk(RiskFilter::All));
    log.update(&LogMessage::Query("NOTES".to_owned()));
    assert_eq!(log.entries().len(), 1);
}

#[test]
fn a_second_press_on_a_heading_turns_the_order_round() {
    let mut log = loaded();
    log.update(&LogMessage::Sort(Column::Target));
    let first = log.entries()[0].target.clone();
    assert_eq!(first, "/g/i/config/m.json");
    log.update(&LogMessage::Sort(Column::Target));
    assert_eq!(log.entries()[0].target, "https://discord.com/api/webhooks/1/x");
}

#[test]
fn a_run_that_is_no_longer_kept_falls_back_to_every_run() {
    let mut log = loaded();
    log.update(&LogMessage::Run(Some(2)));
    log.set_data(Ok(LogData {
        rows: vec![scored(5, "file", "read", "/g/i/a", 1)],
        runs: vec![5],
    }));
    assert_eq!(log.entries().len(), 1);
}

#[test]
fn only_clearing_and_monitoring_need_the_root() {
    assert!(!LogMessage::Clear.is_local());
    assert!(!LogMessage::Monitor.is_local());
    assert!(LogMessage::Query(String::new()).is_local());
}

#[test]
fn each_mod_counts_its_distinct_accesses_and_its_highest_risk() {
    let mut other = scored(1, "process", "start", "powershell -c x", 1);
    other.row.mod_key = "other".to_owned();
    let rows = vec![
        scored(2, "file", "read", "/g/i/config/m.json", 3),
        scored(1, "file", "read", "/g/i/config/m.json", 4),
        scored(1, "file", "read", "/home/p/notes.txt", 1),
        other,
    ];
    let counts = per_mod(&rows);
    assert_eq!(
        counts["m"],
        ModActivity {
            accesses: 2,
            highest: Level::Medium
        }
    );
    assert_eq!(
        counts["other"],
        ModActivity {
            accesses: 1,
            highest: Level::Critical
        }
    );
}

#[test]
fn the_instance_table_keeps_mods_apart_and_finds_them_by_name() {
    let mut log = AccessLog::for_instance(true, true);
    assert!(log.show_mod);
    let mut other = scored(1, "file", "read", "/g/i/config/m.json", 9);
    other.row.mod_key = "other".to_owned();
    log.set_data(Ok(LogData {
        rows: vec![scored(1, "file", "read", "/g/i/config/m.json", 1), other],
        runs: vec![1],
    }));
    assert_eq!(log.entries().len(), 2);
    log.update(&LogMessage::Query("OTHER".to_owned()));
    assert_eq!(log.entries().len(), 1);
    assert_eq!(log.entries()[0].mod_key, "other");
}
