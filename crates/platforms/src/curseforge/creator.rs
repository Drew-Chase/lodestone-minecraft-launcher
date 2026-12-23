//! A CurseForge author, with the projects they work on. The API has no page for an author: their projects are searched by the author's
//! id, and the author is read from those projects.

use serde::Deserialize;

use super::{CfMod, CfPagination, MAX_PAGE, MINECRAFT_GAME_ID, mod_to_search_result, request};
use crate::error::PlatformError;
use crate::http::{get_json, with_query};
use crate::meta::{ContentType, CreatorKind, CreatorProfile};

/// The most pages of an author's projects that are read.
const PAGES: u32 = 10;

#[derive(Debug, Deserialize)]
struct Projects {
    data: Vec<Listed>,
    #[serde(default)]
    pagination: Option<CfPagination>,
}

/// A project with the class CurseForge files it under.
#[derive(Debug, Deserialize)]
struct Listed {
    #[serde(rename = "classId", default)]
    class_id: Option<u32>,
    #[serde(flatten)]
    project: CfMod,
}

/// The content type of a class, or `None` for one the launcher does not list, such as a server plugin.
fn content_of(class_id: Option<u32>) -> Option<ContentType> {
    [
        ContentType::Mod,
        ContentType::Modpack,
        ContentType::ResourcePack,
        ContentType::Shader,
        ContentType::DataPack,
        ContentType::World,
    ]
    .into_iter()
    .find(|content| class_id.is_some() && super::class_id(*content) == class_id)
}

async fn search(credential: Option<&str>, filter: &str, page: u32) -> Result<Projects, PlatformError> {
    // The most downloaded come first, so what a cut list leaves out is the least of it.
    let path = format!(
        "/mods/search?gameId={MINECRAFT_GAME_ID}&{filter}&index={}&pageSize={MAX_PAGE}&sortField=6&sortOrder=desc",
        page * MAX_PAGE
    );
    let (url, client) = request(credential, &path)?;
    let response = get_json(&client, &url).await?;
    serde_json::from_value(response).map_err(|source| PlatformError::Json { url, source })
}

/// The author `id` with their projects. `None` when no project names them.
pub(crate) async fn creator(credential: Option<&str>, id: i64) -> Result<Option<CreatorProfile>, PlatformError> {
    let mut listed: Vec<Listed> = Vec::new();
    for page in 0..PAGES {
        let answer = search(credential, &format!("authorId={id}"), page).await?;
        let total = answer.pagination.map_or(0, |pagination| pagination.total_count);
        let last = answer.data.is_empty();
        listed.extend(answer.data);
        if last || listed.len() as u64 >= total {
            break;
        }
    }
    Ok(profile_of(id, listed))
}

/// Builds the author's profile from the projects that name them.
fn profile_of(id: i64, listed: Vec<Listed>) -> Option<CreatorProfile> {
    let author = listed
        .iter()
        .flat_map(|entry| &entry.project.authors)
        .find(|author| author.id == Some(id))?;
    let mut profile = CreatorProfile {
        id: Some(id.to_string()),
        name: author.name.clone(),
        handle: Some(author.name.clone()),
        kind: CreatorKind::User,
        avatar_url: author.avatar_url.clone(),
        bio: None,
        web_url: author.url.clone(),
        projects: Vec::new(),
    };
    profile.projects = listed
        .into_iter()
        .filter_map(|entry| {
            let mut result = mod_to_search_result(entry.project, content_of(entry.class_id)?);
            result.author = Some(profile.name.clone());
            Some(result)
        })
        .collect();
    Some(profile)
}

/// The author called `name`, whatever its case. The search covers author names among other text, so only a project that lists an author
/// by exactly that name counts.
pub(crate) async fn creator_named(credential: Option<&str>, name: &str) -> Result<Option<CreatorProfile>, PlatformError> {
    let filter = with_query("?", "searchFilter", name);
    let answer = search(credential, filter.trim_start_matches(['?', '&']), 0).await?;
    let id = answer
        .data
        .iter()
        .flat_map(|entry| &entry.project.authors)
        .find(|author| author.name.eq_ignore_ascii_case(name))
        .and_then(|author| author.id);
    match id {
        Some(id) => creator(credential, id).await,
        None => Ok(None),
    }
}

#[cfg(test)]
#[path = "../../tests/curseforge/creator.rs"]
mod tests;
