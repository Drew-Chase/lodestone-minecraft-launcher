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
use std::io::{BufReader, Cursor, Read};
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
    nested_names: HashMap<String, usize>,
    /// Each nested jar's mod id, by the jar that ships it.
    nested_ids: HashMap<String, usize>,
}

/// A jar another jar ships inside itself: the shipping jar's index, the nested file's name, and the id it declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nested {
    pub outer: usize,
    pub file_name: String,
    pub id: Option<String>,
}

impl Resolver {
    /// A resolver over `jars`, with `nested` naming the jars each one ships.
    pub fn new(jars: Vec<ModJar>, nested: Vec<Nested>) -> Self {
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
        let nested: Vec<Nested> = nested.into_iter().filter(|nested| nested.outer < jars.len()).collect();
        let nested_names = nested.iter().map(|nested| (nested.file_name.to_lowercase(), nested.outer)).collect();
        let nested_ids = nested.iter().filter_map(|nested| Some((nested.id.clone()?, nested.outer))).collect();
        Self {
            jars,
            by_name,
            by_id,
            nested_names,
            nested_ids,
        }
    }

    /// Whether `source` names a jar in the folder itself, or a mod id one of them declares. The nested listings are only
    /// worth reading when some source does not.
    pub fn knows_directly(&self, source: &str) -> bool {
        match source.strip_prefix("mixin:") {
            Some(id) => self.by_id.contains_key(id),
            None => file_name_of(source).is_some_and(|name| self.by_name.contains_key(&name.to_lowercase())),
        }
    }

    /// The mod `source` names. A source that matches no jar still resolves, under its own file name or mod id, so what it
    /// did is kept: the jar may have been removed since the run.
    pub fn resolve(&self, source: &str) -> Option<Resolved> {
        if let Some(id) = source.strip_prefix("mixin:") {
            return Some(match self.by_id.get(id).or_else(|| self.nested_ids.get(id)) {
                Some(&index) => self.resolved(index),
                None => Resolved {
                    key: id.to_owned(),
                    jar: String::new(),
                },
            });
        }
        let name = file_name_of(source)?;
        let lower = name.to_lowercase();
        let found = self
            .by_name
            .get(&lower)
            .or_else(|| self.nested_names.get(&lower))
            .copied()
            .or_else(|| self.by_id_prefix(&lower));
        if let Some(index) = found {
            return Some(self.resolved(index));
        }
        Some(Resolved {
            key: stem(&name).to_owned(),
            jar: name,
        })
    }

    /// The jar whose mod, or one of whose nested mods, has the longest id that starts `name` and is followed by a dash.
    /// Fabric extracts a nested jar as `<id>-<version>-<hash>.jar` in `.fabric/processedMods`, which is no name the
    /// shipping jar uses, so the id is what ties the two together.
    fn by_id_prefix(&self, name: &str) -> Option<usize> {
        self.by_id
            .iter()
            .chain(self.nested_ids.iter())
            .filter(|(id, _)| name.strip_prefix(id.to_lowercase().as_str()).is_some_and(|rest| rest.starts_with('-')))
            .max_by_key(|(id, _)| id.len())
            .map(|(_, &index)| index)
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

/// The largest nested jar read for its id. Nested mods are small; anything bigger is a bundled library.
const NESTED_LIMIT: u64 = 64 * 1024 * 1024;

/// The jars `jar` ships inside itself (`META-INF/jars/` for Fabric and Quilt, `META-INF/jarjar/` for Forge and NeoForge),
/// each with the mod id it declares. `outer` is the shipping jar's index. A jar that cannot be read ships none.
pub fn nested_mods(jar: &Path, outer: usize) -> Vec<Nested> {
    let Ok(file) = File::open(jar) else {
        return Vec::new();
    };
    let Ok(mut archive) = zip::ZipArchive::new(BufReader::new(file)) else {
        return Vec::new();
    };
    let names: Vec<String> = archive
        .file_names()
        .filter_map(|path| path.ok().map(|path| path.into_owned()))
        .filter(|path| (path.starts_with("META-INF/jars/") || path.starts_with("META-INF/jarjar/")) && path.ends_with(".jar"))
        .collect();
    let mut nested = Vec::new();
    for path in names {
        let Some(file_name) = path.rsplit('/').next().map(str::to_owned) else {
            continue;
        };
        let mut bytes = Vec::new();
        let id = match archive.by_name(&path) {
            Ok(entry) if entry.size() <= NESTED_LIMIT => entry.take(NESTED_LIMIT).read_to_end(&mut bytes).ok().and_then(|_| declared_id(&bytes)),
            _ => None,
        };
        nested.push(Nested { outer, file_name, id });
    }
    nested
}

/// The mod id a jar's bytes declare: `fabric.mod.json`'s `id`, `quilt.mod.json`'s `quilt_loader.id`, or the first `modId`
/// of a Forge or NeoForge `mods.toml`.
pub fn declared_id(bytes: &[u8]) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut text = |name: &str| -> Option<String> {
        let mut entry = archive.by_name(name).ok()?;
        let mut text = String::new();
        entry.read_to_string(&mut text).ok()?;
        Some(text)
    };
    if let Some(json) = text("fabric.mod.json").and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) {
        return json.get("id")?.as_str().map(str::to_owned);
    }
    if let Some(json) = text("quilt.mod.json").and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) {
        return json.get("quilt_loader")?.get("id")?.as_str().map(str::to_owned);
    }
    let toml = text("META-INF/neoforge.mods.toml").or_else(|| text("META-INF/mods.toml"))?;
    toml.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        (key.trim() == "modId").then(|| value.trim().trim_matches('"').to_owned())
    })
}

#[cfg(test)]
#[path = "../../../tests/app/activity/resolve.rs"]
mod tests;
