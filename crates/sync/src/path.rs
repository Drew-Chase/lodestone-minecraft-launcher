//! The rules a synced path must meet. The server's own check (`Manifest::validPath`) takes any relative UTF-8 path of at
//! most 512 bytes with no control characters or backslashes; the launcher is stricter, so that a path pushed from one
//! platform can be written on every other one, Windows included.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::MAX_PATH_BYTES;

/// A file left out of the manifest, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    /// The path inside the instance, with `/` separators. A name that is not UTF-8 is shown with replacement characters.
    pub path: String,
    /// The rule the path broke.
    pub reason: Reason,
}

/// Why a path cannot sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// A name in the path is not valid UTF-8.
    NotUtf8,
    /// The path is longer than 512 bytes.
    TooLong,
    /// A name is one Windows keeps for devices (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`), with or
    /// without an extension.
    ReservedName,
    /// A name ends in a dot or a space, which Windows drops.
    TrailingDotOrSpace,
    /// A name holds a control character.
    ControlCharacter,
    /// A name holds one of `< > : " | ? * \`.
    ForbiddenCharacter,
    /// Another synced path differs from this one only by case, so the two would be one file on Windows and macOS.
    CaseClash,
}

/// The characters Windows does not allow in a name.
const FORBIDDEN: [char; 8] = ['<', '>', ':', '"', '|', '?', '*', '\\'];

/// The device names Windows keeps, compared without case.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5",
    "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Checks a relative path with `/` separators against every rule but the case clash, which needs the whole list.
pub(crate) fn check(path: &str) -> Result<(), Reason> {
    if path.len() > MAX_PATH_BYTES {
        return Err(Reason::TooLong);
    }
    path.split('/').try_for_each(check_name)
}

/// Checks one name in a path.
fn check_name(name: &str) -> Result<(), Reason> {
    if name.chars().any(char::is_control) {
        return Err(Reason::ControlCharacter);
    }
    if name.contains(FORBIDDEN) {
        return Err(Reason::ForbiddenCharacter);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(Reason::TrailingDotOrSpace);
    }
    if is_reserved(name) {
        return Err(Reason::ReservedName);
    }
    Ok(())
}

/// Whether a name is a Windows device name. Windows reads `CON.txt` and `con .log` as the device too, so the part
/// before the first dot is compared, with trailing spaces removed.
fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    RESERVED.iter().any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

/// Marks each path that another path in the list matches when both are lowercased. The result is in the list's order.
pub(crate) fn case_clashes<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<bool> {
    let lowered: Vec<String> = paths.into_iter().map(str::to_lowercase).collect();
    let mut counts: HashMap<&str, usize> = HashMap::with_capacity(lowered.len());
    for path in &lowered {
        *counts.entry(path.as_str()).or_default() += 1;
    }
    lowered.iter().map(|path| counts[path.as_str()] > 1).collect()
}

#[cfg(test)]
#[path = "../tests/path.rs"]
mod tests;
