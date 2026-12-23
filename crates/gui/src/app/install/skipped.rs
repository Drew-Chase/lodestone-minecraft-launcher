//! The notice for the files a modpack names that the install leaves out. A pack that names a file the launcher cannot fetch
//! or place still installs, and the player is told which files are missing and why, so they can add them by hand.

use lodestone_platforms::{SkipReason, SkippedFile};

use crate::app::lang;

/// How many files the notice names before it counts the rest.
const LISTED: usize = 10;

/// The notice for the files `pack` installs without: a heading, then a line for each file with why it is left out and
/// where to get it when the pack says. `None` when nothing is left out.
pub(crate) fn notice(pack: &str, skipped: &[SkippedFile]) -> Option<String> {
    if skipped.is_empty() {
        return None;
    }
    let heading = lang::fill(&lang::t_count("install.skipped.heading", skipped.len()), &[("name", pack)]);
    let mut lines = vec![heading, String::new()];
    lines.extend(skipped.iter().take(LISTED).map(line));
    if skipped.len() > LISTED {
        lines.push(lang::t_count("install.skipped.more", skipped.len() - LISTED));
    }
    Some(lines.join("\n"))
}

/// The line for one file: its name and why it is left out, then where to get it.
fn line(file: &SkippedFile) -> String {
    let key = match file.reason {
        SkipReason::ByHand => "install.skipped.by_hand",
        SkipReason::JarMod => "install.skipped.jar_mod",
        SkipReason::UnknownKind => "install.skipped.unknown_kind",
    };
    let line = lang::t_with(key, &[("file", file.name.as_str())]);
    match file.website.as_deref() {
        Some(website) => lang::t_with("install.skipped.website", &[("line", line.as_str()), ("website", website)]),
        None => line,
    }
}

#[cfg(test)]
#[path = "../../../tests/app/install/skipped.rs"]
mod tests;
