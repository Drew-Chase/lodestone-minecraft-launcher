//! A Modrinth user or organization, with the projects they publish. Organizations are only in the v3 API, whose projects are written
//! differently from the v2 ones a user's list holds.

use serde::Deserialize;

use super::banner_from;
use crate::error::PlatformError;
use crate::http::get_json;
use crate::meta::{ContentType, Creator, CreatorKind, CreatorProfile, SearchResult};

const V2: &str = "https://api.modrinth.com/v2";
const V3: &str = "https://api.modrinth.com/v3";
const SITE: &str = "https://modrinth.com";

#[derive(Debug, Deserialize)]
struct User {
    id: String,
    username: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    avatar_url: Option<String>,
    #[serde(default)]
    bio: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Organization {
    id: String,
    slug: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Picture {
    url: String,
    #[serde(default)]
    featured: bool,
}

/// A project of either API version. v3 names it `name` and `summary`, and lists its types.
#[derive(Debug, Deserialize)]
struct Project {
    id: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(alias = "name")]
    title: String,
    #[serde(default)]
    project_type: Option<String>,
    #[serde(default)]
    project_types: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    /// v3 writes the one-line text here, and v2 in `description`.
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    updated: Option<String>,
    #[serde(default)]
    gallery: Vec<Picture>,
}

impl Project {
    /// What the project is, or `None` for a type the launcher does not list, such as a server. Modrinth files a data pack as a mod that
    /// runs on the `datapack` loader alone.
    fn content(&self) -> Option<ContentType> {
        let mut types = self.project_type.iter().chain(&self.project_types).map(String::as_str);
        types.find_map(|kind| match kind {
            "mod" if !self.loaders.is_empty() && self.loaders.iter().all(|loader| loader == "datapack") => Some(ContentType::DataPack),
            "mod" => Some(ContentType::Mod),
            "modpack" => Some(ContentType::Modpack),
            "shader" => Some(ContentType::Shader),
            "resourcepack" => Some(ContentType::ResourcePack),
            "datapack" => Some(ContentType::DataPack),
            _ => None,
        })
    }

    fn into_result(self, author: &str) -> Option<SearchResult> {
        let content_type = self.content()?;
        let featured = self.gallery.iter().find(|picture| picture.featured).map(|picture| picture.url.clone());
        Some(SearchResult {
            web_url: Some(super::web_url(&self.id)),
            id: self.id,
            slug: self.slug,
            name: self.title,
            author: Some(author.to_string()),
            description: self.summary.or(self.description).unwrap_or_default(),
            downloads: self.downloads,
            icon_url: self.icon_url,
            banner_url: banner_from(featured, self.gallery.into_iter().map(|picture| picture.url)),
            updated: self.updated,
            content_type,
        })
    }
}

/// The answer to `url`, or `None` when Modrinth has nothing there.
async fn read<T: serde::de::DeserializeOwned>(http: &reqwest::Client, url: &str) -> Result<Option<T>, PlatformError> {
    match get_json(http, url).await {
        Ok(body) => serde_json::from_value(body).map(Some).map_err(|source| PlatformError::Json {
            url: url.to_string(),
            source,
        }),
        Err(PlatformError::UnexpectedResponse { status: 404 | 400, .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `url` with `id` as its last segment, escaped, so a name from another platform cannot reach another address.
fn address(base: &str, id: &str) -> String {
    let id: String = id.bytes().map(escaped).collect();
    format!("{base}/{id}")
}

fn escaped(byte: u8) -> String {
    match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    }
}

/// The user or organization `id`, which may be an id, a user name or a slug. `None` when there is none.
pub(crate) async fn creator(http: &reqwest::Client, id: &str, kind: CreatorKind) -> Result<Option<CreatorProfile>, PlatformError> {
    let (mut profile, projects) = match kind {
        CreatorKind::User => {
            let url = address(&format!("{V2}/user"), id);
            let Some(user) = read::<User>(http, &url).await? else {
                return Ok(None);
            };
            let projects: Vec<Project> = read(http, &format!("{url}/projects")).await?.unwrap_or_default();
            let profile = CreatorProfile {
                web_url: Some(format!("{SITE}/user/{}", user.username)),
                name: user.name.filter(|name| !name.trim().is_empty()).unwrap_or_else(|| user.username.clone()),
                handle: Some(user.username),
                id: Some(user.id),
                kind,
                avatar_url: user.avatar_url,
                bio: user.bio,
                projects: Vec::new(),
            };
            (profile, projects)
        }
        CreatorKind::Organization => {
            let url = address(&format!("{V3}/organization"), id);
            let Some(found) = read::<Organization>(http, &url).await? else {
                return Ok(None);
            };
            let projects: Vec<Project> = read(http, &format!("{url}/projects")).await?.unwrap_or_default();
            let profile = CreatorProfile {
                web_url: Some(format!("{SITE}/organization/{}", found.slug)),
                id: Some(found.id),
                name: found.name,
                handle: Some(found.slug),
                kind,
                avatar_url: found.icon_url,
                bio: found.description,
                projects: Vec::new(),
            };
            (profile, projects)
        }
    };
    profile.bio = profile.bio.map(|bio| bio.trim().to_string()).filter(|bio| !bio.is_empty());
    profile.projects = projects.into_iter().filter_map(|project| project.into_result(&profile.name)).collect();
    Ok(Some(profile))
}

/// The organization that owns a project, as the first entry of its creators. An organization that cannot be read is left out, and the
/// project still loads.
pub(super) async fn owner(http: &reqwest::Client, project: &str) -> Option<Creator> {
    let url = format!("{}/organization", address(&format!("{V3}/project"), project));
    match read::<Organization>(http, &url).await {
        Ok(found) => found.map(|found| Creator {
            id: Some(found.id),
            kind: CreatorKind::Organization,
            handle: Some(found.slug),
            name: found.name,
            role: None,
            avatar_url: found.icon_url,
        }),
        Err(error) => {
            tracing::warn!("reading the organization of a Modrinth project failed: {error}");
            None
        }
    }
}

#[cfg(test)]
#[path = "../../tests/modrinth/creator.rs"]
mod tests;
