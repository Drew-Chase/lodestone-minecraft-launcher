//! The agent's log: one JSON object a line. An access line carries its running totals, so a later line for the same access
//! replaces an earlier one. A status line says something about the agent itself, such as a JDK class it left alone.

use std::collections::HashMap;
use std::io::BufRead;

use serde::Deserialize;

/// One distinct access, with its totals at the last line the agent wrote for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The code sources on the stack, the one that made the access first.
    pub sources: Vec<String>,
    pub kind: String,
    pub operation: String,
    pub target: String,
    pub count: i64,
    /// Milliseconds since the Unix epoch.
    pub first: i64,
    pub last: i64,
}

/// A line about the agent itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub status: String,
    pub detail: String,
}

/// Everything one run's log holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Log {
    pub events: Vec<Event>,
    pub statuses: Vec<Status>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Event {
        src: Vec<String>,
        kind: String,
        op: String,
        target: String,
        count: i64,
        first: i64,
        last: i64,
    },
    Status {
        status: String,
        #[serde(default)]
        detail: String,
    },
}

/// Reads a log. A line that does not parse, such as the half line a killed game left, is skipped.
pub fn parse(reader: impl BufRead) -> Log {
    let mut order: Vec<(Vec<String>, String, String, String)> = Vec::new();
    let mut latest: HashMap<(Vec<String>, String, String, String), Event> = HashMap::new();
    let mut statuses = Vec::new();
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Line>(&line) {
            Ok(Line::Event {
                src,
                kind,
                op,
                target,
                count,
                first,
                last,
            }) => {
                let key = (src.clone(), kind.clone(), op.clone(), target.clone());
                let event = Event {
                    sources: src,
                    kind,
                    operation: op,
                    target,
                    count,
                    first,
                    last,
                };
                if latest.insert(key.clone(), event).is_none() {
                    order.push(key);
                }
            }
            Ok(Line::Status { status, detail }) => statuses.push(Status { status, detail }),
            Err(_) => {}
        }
    }
    let events = order.into_iter().filter_map(|key| latest.remove(&key)).collect();
    Log { events, statuses }
}

#[cfg(test)]
#[path = "../../../tests/app/activity/event.rs"]
mod tests;
