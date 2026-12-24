//! Reading a `fabric.mod.json` that modcrawl refuses. Fabric Loader takes files that strict JSON does not allow, most often a
//! description with a line break written into it, and fields in shapes modcrawl does not know, such as an icon given per
//! size. A mod like that runs, so its id, its version and what it depends on have to be read all the same.

use std::path::Path;

use serde_json::Value;
use zipcrawl::ZipManager;

use super::author_name;
use crate::meta::{ModDependency, ModDependencyKind, ModInfo};

/// Fabric's dependency fields, with what each one means.
const RELATIONS: [(&str, ModDependencyKind); 5] = [
    ("depends", ModDependencyKind::Required),
    ("recommends", ModDependencyKind::Recommended),
    ("suggests", ModDependencyKind::Suggested),
    ("breaks", ModDependencyKind::Incompatible),
    ("conflicts", ModDependencyKind::Discouraged),
];

/// What the jar's `fabric.mod.json` declares. `None` when it has none, or one that names no id.
pub(crate) fn extract_lenient(jar: &Path) -> Option<ModInfo> {
    let mut archive = ZipManager::new(jar).ok()?;
    let raw = archive.read_to_string("fabric.mod.json").ok()?;
    let document = parse_lenient(&raw)?;
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
    let dependencies = RELATIONS
        .into_iter()
        .filter_map(|(field, kind)| Some((document.get(field)?.as_object()?, kind)))
        .flat_map(|(entries, kind)| {
            entries.iter().map(move |(id, range)| ModDependency {
                id: id.clone(),
                kind,
                version_range: range_of(range),
            })
        })
        .collect();
    Some(ModInfo {
        loader: "fabric",
        id: text(&document, "id")?,
        version: text(&document, "version"),
        name: text(&document, "name"),
        description: text(&document, "description"),
        authors: document
            .get("authors")
            .and_then(Value::as_array)
            .map(|authors| authors.iter().filter_map(author_name).collect())
            .unwrap_or_default(),
        license: text(&document, "license"),
        homepage: document.get("contact").and_then(|contact| text(contact, "homepage")),
        dependencies,
    })
}

/// A range is one predicate, or a list of which any may hold.
fn range_of(value: &Value) -> Option<String> {
    match value {
        Value::String(range) => Some(range.clone()),
        Value::Array(ranges) => Some(ranges.iter().filter_map(Value::as_str).collect::<Vec<&str>>().join(" || ")),
        _ => None,
    }
}

/// Parses JSON whose strings may hold raw control characters.
pub(crate) fn parse_lenient(text: &str) -> Option<Value> {
    serde_json::from_str(text).or_else(|_| serde_json::from_str(&escape_controls(text))).ok()
}

/// `text` with every control character inside a string written as its escape.
fn escape_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut in_string, mut escaped) = (false, false);
    for character in text.chars() {
        if in_string && character.is_ascii_control() && character != '\u{7f}' {
            // A backslash before a raw line break is dropped with it, since the pair is no escape JSON knows.
            if escaped {
                out.pop();
            }
            out.push_str(&format!("\\u{:04x}", u32::from(character)));
            escaped = false;
            continue;
        }
        match character {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            _ => {}
        }
        out.push(character);
    }
    out
}

#[cfg(test)]
#[path = "../../tests/mod_info/fabric.rs"]
mod tests;
