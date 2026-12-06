//! What Modgrade answers, and the values a lookup asks about.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The SHA-1 of zero bytes.
pub const EMPTY_SHA1: &str = "da39a3ee5e6b4b0d3255bfef95601890afd80709";

/// One value a lookup asks about.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Query {
    /// A file's SHA-1, as 40 lower-case hex digits.
    Sha1(String),
    /// A Modrinth project id.
    Modrinth(String),
    /// A CurseForge project id.
    CurseForge(u64),
}

impl Query {
    /// A file's SHA-1. `None` unless it is 40 hex digits, which is all Modgrade accepts, and for the hash of an empty file,
    /// which says nothing about a mod and matches whatever empty file someone once uploaded.
    pub fn sha1(hash: &str) -> Option<Self> {
        let hash = hash.trim().to_ascii_lowercase();
        let valid = hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) && hash != EMPTY_SHA1;
        valid.then_some(Self::Sha1(hash))
    }

    /// A Modrinth project id. `None` unless it is the short base-62 id Modrinth gives projects, so nothing that needs
    /// escaping reaches the address.
    pub fn modrinth(id: &str) -> Option<Self> {
        let id = id.trim();
        (!id.is_empty() && id.len() <= 16 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())).then(|| Self::Modrinth(id.to_owned()))
    }

    /// The parameter and the value a lookup carries this query as.
    pub fn parameter(&self) -> (&'static str, String) {
        match self {
            Query::Sha1(hash) => ("sha1", hash.clone()),
            Query::Modrinth(id) => ("modrinth", id.clone()),
            Query::CurseForge(id) => ("curseforge", id.to_string()),
        }
    }

    /// The `query` field of the answer for this query, such as `modrinth:AANobbMI`.
    pub fn key(&self) -> String {
        let (name, value) = self.parameter();
        format!("{name}:{value}")
    }
}

/// What Modgrade's checks found. A value this client does not know yet is kept as it came.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Security {
    /// Nothing was found in the files checked. It does not prove the project is harmless.
    Passed,
    /// Something worth a look was found.
    Warning,
    /// Malware was found.
    Malware,
    /// Some current file was not checked, or not read in full.
    NotChecked,
    Other(String),
}

impl Security {
    pub fn from_key(key: &str) -> Self {
        match key {
            "passed" | "nothing_found" => Security::Passed,
            "warning" => Security::Warning,
            "malware" => Security::Malware,
            "not_checked" | "partly_checked" => Security::NotChecked,
            other => Security::Other(other.to_owned()),
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Security::Passed => "passed",
            Security::Warning => "warning",
            Security::Malware => "malware",
            Security::NotChecked => "not_checked",
            Security::Other(other) => other,
        }
    }
}

/// Written as Modgrade writes it, so a kept answer reads back the same.
impl Serialize for Security {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for Security {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Security::from_key(&String::deserialize(deserializer)?))
    }
}

/// How much of a project's current files Modgrade has checked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Coverage {
    pub latest_files: u32,
    pub checked: u32,
    pub code_read: u32,
    pub read_in_part: u32,
    pub cannot_check: u32,
}

/// The project an answer is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub title: String,
    /// The project's Modgrade page, which Modgrade's terms ask to be linked wherever its data shows.
    pub url: String,
    pub security: Security,
    #[serde(default, deserialize_with = "nullable_list")]
    pub malware_platforms: Vec<String>,
    #[serde(default)]
    pub malware_confirmed: Option<bool>,
    /// `project` when every download is affected, `some_files` when only some are.
    #[serde(default)]
    pub malware_scope: Option<String>,
    #[serde(default)]
    pub coverage: Option<Coverage>,
    #[serde(default)]
    pub modrinth_id: Option<String>,
    #[serde(default)]
    pub curseforge_id: Option<u64>,
    /// Stable reason codes such as `steals_logins` or `discord_webhook`. New codes may appear.
    #[serde(default, deserialize_with = "nullable_list")]
    pub reasons: Vec<String>,
    /// When the project was last checked, in ISO 8601.
    #[serde(default)]
    pub checked_at: Option<String>,
}

/// What a SHA-1 lookup found for the file itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResult {
    pub sha1: String,
    pub result: Security,
}

/// The answer for one value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The value this answers, as [`Query::key`] writes it.
    pub query: String,
    #[serde(default)]
    pub found: bool,
    #[serde(default)]
    pub project: Option<Project>,
    /// For an id lookup: whether the malware is on the platform asked about.
    #[serde(default)]
    pub malware_on_this_platform: Option<bool>,
    /// For a SHA-1 lookup: the result for that file.
    #[serde(default)]
    pub file: Option<FileResult>,
}

impl Answer {
    /// What this answer says of the mod: the file's own result when it names one, else the project's.
    pub fn security(&self) -> Option<&Security> {
        if !self.found {
            return None;
        }
        self.file
            .as_ref()
            .map(|file| &file.result)
            .or_else(|| self.project.as_ref().map(|project| &project.security))
    }

    /// Whether Modgrade confirms malware in exactly this download: the file itself is malware, or the platform asked about
    /// carries confirmed malware.
    pub fn confirmed_malware(&self) -> bool {
        if self.file.as_ref().is_some_and(|file| file.result == Security::Malware) {
            return true;
        }
        self.malware_on_this_platform == Some(true) && self.project.as_ref().is_some_and(|project| project.malware_confirmed == Some(true))
    }
}

fn nullable_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::<Vec<String>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize)]
struct Lookup {
    results: Vec<Answer>,
}

/// The answers of a lookup's body.
pub fn parse(body: &str) -> Result<Vec<Answer>, serde_json::Error> {
    serde_json::from_str::<Lookup>(body).map(|lookup| lookup.results)
}

#[cfg(test)]
#[path = "../tests/model.rs"]
mod tests;
