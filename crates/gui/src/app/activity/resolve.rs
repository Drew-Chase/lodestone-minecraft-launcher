//! Which mod a code source is. The agent reports where each class was loaded from, in the loader's own form:
//!
//! - Fabric and Quilt: `file:/…/mods/sodium.jar`, and for a jar nested in another, `file:/…/.fabric/processedMods/inner.jar`
//! - Forge and NeoForge: `union:/…/mods/jei.jar#123!/`, with any nested jar after the outer one
//! - a Mixin handler merged into Minecraft's code: `mixin:<mod id>`
//!
//! A source is matched to a jar in `mods/` by its file name, without `.disabled`. A nested jar is matched to the jar that
//! ships it, through the `META-INF/jars/` (Fabric, Quilt) and `META-INF/jarjar/` (Forge, NeoForge) entries of each jar.

use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// A jar in `mods/`, as a source is matched against it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModJar {
    /// The file name on disk, `.disabled` included.
    pub file_name: String,
    /// The id the jar declares, when it declares one.
    pub id: Option<String>,
}

impl ModJar {
    /// The key a mod's log is kept under: its declared id, or its file stem.
    pub fn key(&self) -> String {
        key_of(&self.file_name, self.id.as_deref())
    }
}

/// The key a mod's log is kept under: `id` when the jar declares one, otherwise the file name without `.jar` and
/// `.disabled`. An id survives an update and a switch, so the log follows the mod.
pub fn key_of(file_name: &str, id: Option<&str>) -> String {
    match id {
        Some(id) if !id.is_empty() => id.to_owned(),
        _ => stem(file_name).to_owned(),
    }
}

/// `file_name` without `.disabled` and `.jar`.
pub fn stem(file_name: &str) -> &str {
    let name = file_name.strip_suffix(".disabled").unwrap_or(file_name);
    name.strip_suffix(".jar").unwrap_or(name)
}

/// The mod a source resolved to: the key its log is kept under, and its jar's file name (empty when none was found).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub key: String,
    pub jar: String,
}

/// Matches sources to the jars of one `mods/` folder.
#[derive(Debug, Default)]
pub struct Resolver {
    jars: Vec<ModJar>,
    /// Each jar by its file name in lower case, without `.disabled`.
    by_name: HashMap<String, usize>,
    by_id: HashMap<String, usize>,
    /// Each nested jar's file name in lower case, by the jar that ships it.
    nested: HashMap<String, usize>,
}

impl Resolver {
    /// A resolver over `jars`, with `nested` naming the jars each one ships: (outer index, inner file name).
    pub fn new(jars: Vec<ModJar>, nested: Vec<(usize, String)>) -> Self {
        let by_name = jars
            .iter()
            .enumerate()
            .map(|(index, jar)| (enabled_name(&jar.file_name).to_lowercase(), index))
            .collect();
        let by_id = jars
            .iter()
            .enumerate()
            .filter_map(|(index, jar)| Some((jar.id.clone()?, index)))
            .collect();
        let nested = nested
            .into_iter()
            .filter(|(index, _)| *index < jars.len())
            .map(|(index, name)| (name.to_lowercase(), index))
            .collect();
        Self {
            jars,
            by_name,
            by_id,
            nested,
        }
    }

    /// The mod `source` names. A source that matches no jar still resolves, under its own file name or mod id, so what it
    /// did is kept: the jar may have been removed since the run.
    pub fn resolve(&self, source: &str) -> Option<Resolved> {
        if let Some(id) = source.strip_prefix("mixin:") {
            return Some(match self.by_id.get(id) {
                Some(&index) => self.resolved(index),
                None => Resolved {
                    key: id.to_owned(),
                    jar: String::new(),
                },
            });
        }
        let name = file_name_of(source)?;
        let lower = name.to_lowercase();
        if let Some(&index) = self.by_name.get(&lower).or_else(|| self.nested.get(&lower)) {
            return Some(self.resolved(index));
        }
        Some(Resolved {
            key: stem(&name).to_owned(),
            jar: name,
        })
    }

    fn resolved(&self, index: usize) -> Resolved {
        let jar = &self.jars[index];
        Resolved {
            key: jar.key(),
            jar: jar.file_name.clone(),
        }
    }
}

/// `file_name` as an enabled jar's name: without a trailing `.disabled`.
fn enabled_name(file_name: &str) -> &str {
    file_name.strip_suffix(".disabled").unwrap_or(file_name)
}

/// The file name of the outermost jar a location names: `jar:`, `union:` and `file:` are taken off, and so is anything after
/// `#` (Forge's jar-in-jar marker) or `!/` (a path inside the jar). `None` for a location with no file name.
pub fn file_name_of(location: &str) -> Option<String> {
    let mut rest = location;
    loop {
        let before = rest;
        for scheme in ["jar:", "union:", "file:"] {
            rest = rest.strip_prefix(scheme).unwrap_or(rest);
        }
        if rest == before {
            break;
        }
    }
    let end = [rest.find('#'), rest.find("!/")].into_iter().flatten().min().unwrap_or(rest.len());
    let path = rest[..end].trim_end_matches(['/', '\\']);
    let name = path.rsplit(['/', '\\']).next()?;
    (!name.is_empty()).then(|| name.to_owned())
}

/// The file names of the jars `jar` ships inside itself. A jar that cannot be read ships none.
pub fn nested_jars(jar: &Path) -> Vec<String> {
    let Ok(file) = File::open(jar) else {
        return Vec::new();
    };
    let Ok(mut archive) = zip::ZipArchive::new(BufReader::new(file)) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index_raw(index) else {
            continue;
        };
        let Ok(path) = entry.name() else {
            continue;
        };
        let nested = path.starts_with("META-INF/jars/") || path.starts_with("META-INF/jarjar/");
        if nested
            && path.ends_with(".jar")
            && let Some(name) = path.rsplit('/').next()
        {
            names.push(name.to_owned());
        }
    }
    names
}

#[cfg(test)]
#[path = "../../../tests/app/activity/resolve.rs"]
mod tests;
