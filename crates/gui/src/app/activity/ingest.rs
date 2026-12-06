//! Turning one run's agent log into the rows the database keeps. Runs on the blocking pool: it reads the log, the jars in
//! `mods/` and, when a source names a jar nested in another, the jars' own listings.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use tracing::{info, warn};

use super::event::{self, Log};
use super::resolve::{ModJar, Resolved, Resolver, nested_jars};
use crate::app::database::activity::ActivityRow;
use crate::app::pages::instance::files::mods;

/// The run a log file belongs to: its name is the run's start, in milliseconds since the Unix epoch.
pub fn run_of(log: &Path) -> Option<i64> {
    log.file_stem()?.to_str()?.parse().ok()
}

/// Reads the log at `log` for `instance`, whose jars are in `mods_dir`, into rows. A log with no accesses gives none.
pub fn read(log: &Path, instance: &str, mods_dir: &Path) -> Result<Vec<ActivityRow>, String> {
    let run = run_of(log).ok_or_else(|| format!("{} is not named after its run", log.display()))?;
    let file = File::open(log).map_err(|error| error.to_string())?;
    let parsed = event::parse(BufReader::new(file));
    for status in &parsed.statuses {
        match status.status.as_str() {
            "started" => info!("The activity agent ran on Java {}", status.detail),
            "skipped" | "disabled" | "modules" | "dropped" => {
                warn!("The activity agent reported {}: {}", status.status, status.detail);
            }
            _ => {}
        }
    }
    if parsed.events.is_empty() {
        return Ok(Vec::new());
    }
    let resolver = resolver_for(mods_dir, &parsed);
    Ok(rows(&parsed, &resolver, instance, run))
}

/// A resolver over the jars in `mods_dir`. The jars' nested listings are read only when some source names a jar that is not
/// in the folder itself, which is the only case they decide.
fn resolver_for(mods_dir: &Path, log: &Log) -> Resolver {
    let files = mods::scan(mods_dir);
    let jars: Vec<ModJar> = files
        .iter()
        .map(|file| ModJar {
            file_name: file.file_name.clone(),
            id: file.id.clone(),
        })
        .collect();
    let plain = Resolver::new(jars.clone(), Vec::new());
    let unmatched = log.events.iter().flat_map(|event| &event.sources).any(|source| {
        !source.starts_with("mixin:")
            && plain
                .resolve(source)
                .is_some_and(|resolved| !jars.iter().any(|jar| jar.file_name == resolved.jar))
    });
    if !unmatched {
        return plain;
    }
    let nested = jars
        .iter()
        .enumerate()
        .flat_map(|(index, jar)| nested_jars(&mods_dir.join(&jar.file_name)).into_iter().map(move |name| (index, name)))
        .collect();
    Resolver::new(jars, nested)
}

/// What makes two rows of one run the same access: the mod, the mod it went through, the kind, the operation and the target.
type RowKey = (String, String, String, String, String);

/// The rows of `log`: one for the mod that made each access, and one for each mod that called into it, marked with the mod
/// the access went through. A mod named twice on one stack, through a jar it ships, counts once.
pub fn rows(log: &Log, resolver: &Resolver, instance: &str, run: i64) -> Vec<ActivityRow> {
    let mut out: Vec<ActivityRow> = Vec::new();
    let mut index: HashMap<RowKey, usize> = HashMap::new();
    for event in &log.events {
        let mut mods: Vec<Resolved> = Vec::new();
        for source in &event.sources {
            if let Some(resolved) = resolver.resolve(source)
                && !mods.iter().any(|known| known.key == resolved.key)
            {
                mods.push(resolved);
            }
        }
        let Some(maker) = mods.first() else {
            continue;
        };
        for (position, resolved) in mods.iter().enumerate() {
            let via = if position == 0 { String::new() } else { maker.key.clone() };
            let row = ActivityRow {
                instance: instance.to_owned(),
                run,
                mod_key: resolved.key.clone(),
                jar: resolved.jar.clone(),
                via,
                kind: event.kind.clone(),
                operation: event.operation.clone(),
                target: event.target.clone(),
                count: event.count,
                first_at: event.first,
                last_at: event.last,
            };
            merge(&mut out, &mut index, row);
        }
    }
    out
}

/// Adds `row`, or folds it into the row already there for the same access: two stacks can resolve to the same mods.
fn merge(rows: &mut Vec<ActivityRow>, index: &mut HashMap<RowKey, usize>, row: ActivityRow) {
    let key = (
        row.mod_key.clone(),
        row.via.clone(),
        row.kind.clone(),
        row.operation.clone(),
        row.target.clone(),
    );
    match index.get(&key).and_then(|&at| rows.get_mut(at)) {
        Some(known) => {
            known.count += row.count;
            known.first_at = known.first_at.min(row.first_at);
            known.last_at = known.last_at.max(row.last_at);
        }
        None => {
            index.insert(key, rows.len());
            rows.push(row);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/app/activity/ingest.rs"]
mod tests;
