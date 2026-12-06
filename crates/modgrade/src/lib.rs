//! A client for Modgrade's public API (<https://modgrade.com/developers>), which says whether Modgrade's checks of a mod's
//! files found malware or something to warn about.
//!
//! A lookup asks about many mods at once, by file SHA-1, Modrinth project id or CurseForge project id, at most
//! [`BATCH_LIMIT`] values a request. Each answer names the value it is for (`query`), so answers are matched by that and
//! never by their order. Modgrade asks for no more than 60 lookups a minute from one address, so the [`Client`] sends one
//! request at a time with a pause between them, and waits out a `Retry-After` once before giving up.
//!
//! Modgrade's terms ask that its data is shown with a link to the project's Modgrade page, which is [`Project::url`].
//! Letter grades were retired in November 2026, so only the security result is read.
//!
//! This crate has no GUI code.

mod client;
mod model;

pub use client::{Client, Error};
pub use model::{Answer, Coverage, FileResult, Project, Query, Security, parse};

/// The most values one lookup may carry.
pub const BATCH_LIMIT: usize = 100;

/// The lookup endpoint.
pub const LOOKUP_URL: &str = "https://modgrade.com/api/v1/projects";

/// The Modgrade page of one file, by its SHA-1. Modgrade's own project pages link their files this way; the API does not name
/// it, so it is built here, and only for a file a lookup found.
pub fn file_page(sha1: &str) -> String {
    format!("https://modgrade.com/file/{}", sha1.to_ascii_lowercase())
}

/// Splits `queries` into lookups of at most [`BATCH_LIMIT`] values each, dropping repeats.
pub fn batches(queries: &[Query]) -> Vec<Vec<Query>> {
    let mut unique: Vec<Query> = Vec::with_capacity(queries.len());
    for query in queries {
        if !unique.contains(query) {
            unique.push(query.clone());
        }
    }
    unique.chunks(BATCH_LIMIT).map(<[Query]>::to_vec).collect()
}

/// The address of one lookup: each kind of value goes in its own parameter, comma-separated.
pub fn lookup_url(batch: &[Query]) -> String {
    let mut parameters: Vec<(&str, Vec<String>)> = Vec::new();
    for query in batch {
        let (name, value) = query.parameter();
        match parameters.iter_mut().find(|(known, _)| *known == name) {
            Some((_, values)) => values.push(value),
            None => parameters.push((name, vec![value])),
        }
    }
    let joined: Vec<String> = parameters
        .into_iter()
        .map(|(name, values)| format!("{name}={}", values.join(",")))
        .collect();
    format!("{LOOKUP_URL}?{}", joined.join("&"))
}

#[cfg(test)]
#[path = "../tests/lib.rs"]
mod tests;
