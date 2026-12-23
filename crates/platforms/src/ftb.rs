//! FTB — hand-rolled binding for `api.feed-the-beast.com/v1/modpacks`
//! (the FTB App API).
//!
//! Search returns pack ids only, so each page is hydrated with details calls;
//! version files carry direct CDN urls and install paths. A pack lists its
//! versions oldest first, each with the channel it is published on.

use std::path::{Path, PathBuf};

use futures_util::future::join_all;
use serde::Deserialize;
use simple_download_utility::DownloadProgress;
use tokio::sync::mpsc::Sender;

use crate::PlatformKind;
use crate::error::PlatformError;
use crate::http::{HYDRATION_CHUNK, download_files, get_json};
use crate::meta::{
    Channel, ContentDetails, ContentType, ContentVersion, Creator, CreatorKind, CreatorProfile, DescriptionFormat, Facets, Modpack, ModpackFile,
    ProjectInfo, SearchPage, SearchQuery, SearchResult,
};
use crate::modpack::combined_forge;
use crate::paths::is_contained;
use crate::sealed;
use crate::time::rfc3339;
use lodestone_net::download::Target;

/// Marker for FTB (https://feed-the-beast.com).
pub struct Ftb;

const BASE: &str = "https://api.feed-the-beast.com/v1/modpacks";
/// The most ids one search asks for. The endpoints page by count rather than
/// by offset, so a page past this many hits is not reachable.
const MAX_SEARCH: usize = 100;

/// One FTB file of a modpack version: an install path plus a direct CDN url.
#[derive(Debug, Deserialize)]
struct FtbFile {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    sha1: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    /// Set on a file only a server runs, which a client's install leaves out.
    #[serde(default, rename = "serveronly")]
    server_only: bool,
    /// The file's project and file on CurseForge, for a mod FTB does not host itself.
    #[serde(default)]
    curseforge: Option<FtbCurseForge>,
}

/// Where a file is on CurseForge. FTB writes the ids as text, and older answers as numbers.
#[derive(Debug, Deserialize)]
struct FtbCurseForge {
    #[serde(default)]
    project: Option<serde_json::Value>,
    #[serde(default)]
    file: Option<serde_json::Value>,
}

impl FtbCurseForge {
    /// The project and file ids as text, when both are given.
    fn ids(&self) -> Option<(String, String)> {
        let text = |value: &Option<serde_json::Value>| match value.as_ref()? {
            serde_json::Value::Number(number) => Some(number.to_string()),
            serde_json::Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
            _ => None,
        };
        text(&self.project).zip(text(&self.file))
    }
}

impl FtbFile {
    /// The file's path in the instance, `directory/name`. Paths are "./kubejs"-style relative to the instance root. A path
    /// that would leave the instance is an error, and a file with no name is skipped.
    fn relative(&self) -> Option<Result<String, PlatformError>> {
        let name = self.name.as_deref()?;
        let directory = self.path.as_deref().unwrap_or_default().trim_start_matches("./").trim_matches('/');
        let path = if directory.is_empty() {
            name.to_string()
        } else {
            format!("{directory}/{name}")
        };
        Some(if is_contained(&path) {
            Ok(path)
        } else {
            Err(PlatformError::UnsafePath { path })
        })
    }

    /// The address the file downloads from, when FTB gives one.
    fn address(&self) -> Option<&str> {
        self.url.as_deref().map(str::trim).filter(|url| !url.is_empty())
    }
}

/// A version target: game, modloader, or runtime.
#[derive(Debug, Deserialize)]
struct FtbTarget {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(rename = "type", default)]
    target_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FtbVersion {
    id: i64,
    name: String,
    /// The channel the version is published on: `release`, `beta` or `alpha`.
    #[serde(rename = "type", default)]
    channel: Option<String>,
    /// When the version was last changed, in seconds since 1970.
    #[serde(default)]
    updated: Option<i64>,
    #[serde(default)]
    targets: Vec<FtbTarget>,
    #[serde(default)]
    files: Vec<FtbFile>,
}

#[derive(Debug, Deserialize)]
struct FtbArt {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    width: Option<u64>,
    #[serde(default)]
    height: Option<u64>,
}

/// The largest picture a pack offers. FTB lists several sizes, and the biggest reads best as a banner.
fn largest_art(art: Vec<FtbArt>) -> Option<String> {
    art.into_iter()
        .filter(|art| art.url.is_some())
        .max_by_key(|art| art.width.unwrap_or(0) * art.height.unwrap_or(0))
        .and_then(|art| art.url)
}

/// Someone a pack credits. FTB's own packs credit its team.
#[derive(Debug, Deserialize)]
struct FtbAuthor {
    #[serde(default)]
    id: Option<i64>,
    name: String,
}

#[derive(Debug, Deserialize)]
struct FtbPack {
    id: i64,
    name: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    synopsis: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    installs: Option<i64>,
    #[serde(default)]
    art: Vec<FtbArt>,
    #[serde(default)]
    authors: Vec<FtbAuthor>,
    #[serde(default)]
    versions: Vec<FtbVersion>,
}

/// The search response: `{ status, packs: [ids], curseforge: [cfIds], count }`.
#[derive(Debug, Deserialize)]
struct FtbSearchResponse {
    #[serde(alias = "packs", default)]
    ids: Vec<i64>,
    /// How many packs match the search in all.
    #[serde(default)]
    count: Option<u64>,
}

impl FtbPack {
    fn author(&self) -> Option<String> {
        self.authors.first().map(|author| author.name.clone())
    }

    fn into_details(self) -> ContentDetails {
        let author = self.author();
        let creators = self
            .authors
            .into_iter()
            .map(|author| Creator {
                id: author.id.map(|id| id.to_string()),
                kind: CreatorKind::User,
                handle: None,
                name: author.name,
                role: None,
                avatar_url: None,
            })
            .collect();
        ContentDetails {
            id: self.id.to_string(),
            slug: self.slug,
            name: self.name,
            author,
            summary: self.synopsis.unwrap_or_default(),
            description: self.description,
            description_format: DescriptionFormat::default(),
            downloads: self.installs.unwrap_or(0).max(0) as u64,
            icon_url: largest_art(self.art),
            web_url: Some(web_page(self.id)),
            content_type: ContentType::Modpack,
            info: ProjectInfo {
                creators,
                ..ProjectInfo::default()
            },
        }
    }

    fn into_search_result(self) -> SearchResult {
        SearchResult {
            author: self.author(),
            id: self.id.to_string(),
            slug: self.slug,
            name: self.name,
            description: self.synopsis.unwrap_or_default(),
            downloads: self.installs.unwrap_or(0).max(0) as u64,
            icon_url: largest_art(self.art),
            banner_url: None,
            web_url: Some(web_page(self.id)),
            updated: None,
            content_type: ContentType::Modpack,
        }
    }
}

/// How many of FTB's packs are read to find the ones a creator is credited on. FTB lists about this many.
const CREATOR_PACKS: u32 = 100;

/// The creator called `name`, with the packs that credit them. FTB has no list of a creator's packs, so its own list is read and every
/// pack in it looked at. `None` when no pack credits the name.
pub(crate) async fn creator_named(http: &reqwest::Client, name: &str) -> Result<Option<CreatorProfile>, PlatformError> {
    let query = SearchQuery {
        limit: CREATOR_PACKS,
        ..SearchQuery::new(ContentType::Modpack)
    };
    let page = <Ftb as PlatformKind>::search(http, None, &query).await?;
    Ok(profile_of(name, page.hits))
}

/// The profile of `name` over the packs of `hits` that credit them.
fn profile_of(name: &str, hits: Vec<SearchResult>) -> Option<CreatorProfile> {
    let projects: Vec<SearchResult> = hits
        .into_iter()
        .filter(|hit| hit.author.as_deref().is_some_and(|author| author.eq_ignore_ascii_case(name)))
        .collect();
    let name = projects.first()?.author.clone()?;
    Some(CreatorProfile {
        id: None,
        handle: None,
        name,
        kind: CreatorKind::User,
        avatar_url: None,
        bio: None,
        web_url: None,
        projects,
    })
}

/// The address of a pack's page on FTB's site, which finds a pack by its id. The API gives no address of its own.
fn web_page(id: i64) -> String {
    format!("https://www.feed-the-beast.com/modpacks/{id}")
}

fn version_targets(version: &FtbVersion) -> (Vec<String>, Vec<String>) {
    let mut minecraft_versions = Vec::new();
    let mut loaders = Vec::new();
    for target in &version.targets {
        match target.target_type.as_deref() {
            Some("game") => {
                if let Some(version) = &target.version {
                    minecraft_versions.push(version.clone());
                }
            }
            Some("modloader") => {
                if let Some(name) = &target.name {
                    loaders.push(name.to_lowercase());
                }
            }
            _ => {}
        }
    }
    (minecraft_versions, loaders)
}

/// The channel a version is published on. FTB names one of three, and anything else is left unsaid.
fn channel_of(version: &FtbVersion) -> Option<Channel> {
    match version.channel.as_deref()?.to_ascii_lowercase().as_str() {
        "release" => Some(Channel::Release),
        "beta" => Some(Channel::Beta),
        "alpha" => Some(Channel::Alpha),
        _ => None,
    }
}

/// A pack's versions, newest first. FTB lists them oldest first, so the list is turned round, and then put in order of
/// the time each was last changed where every version gives one.
fn listed_versions(id: &str, mut versions: Vec<FtbVersion>) -> Vec<ContentVersion> {
    versions.reverse();
    if versions.iter().all(|version| version.updated.is_some()) {
        versions.sort_by_key(|version| std::cmp::Reverse(version.updated));
    }
    versions
        .into_iter()
        .map(|version| {
            let (minecraft_versions, loaders) = version_targets(&version);
            ContentVersion {
                id: version.id.to_string(),
                project_id: Some(id.to_string()),
                name: Some(version.name.clone()),
                channel: channel_of(&version),
                date: version.updated.filter(|updated| *updated > 0).map(rfc3339),
                version_number: version.name,
                content_type: ContentType::Modpack,
                minecraft_versions,
                loaders,
                downloads: 0,
                changelog_url: None,
                files: Vec::new(),
                changelog: None,
                dependencies: Vec::new(),
            }
        })
        .collect()
}

async fn fetch_pack(http: &reqwest::Client, id: &str) -> Result<FtbPack, PlatformError> {
    let url = format!("{BASE}/public/modpack/{id}");
    let response = get_json(http, &url).await?;
    // FTB responses are flat — no envelope around the payload.
    serde_json::from_value(response).map_err(|source| PlatformError::Json { url: url.clone(), source })
}

impl sealed::Sealed for Ftb {}
impl PlatformKind for Ftb {
    const NAME: &'static str = "ftb";
    const CONTENT_TYPES: &'static [ContentType] = &[ContentType::Modpack];
    const SUPPORTS_MODPACK_ARCHIVE: bool = false;

    async fn search(http: &reqwest::Client, _credential: Option<&str>, query: &SearchQuery) -> Result<SearchPage, PlatformError> {
        // The endpoints take a count rather than an offset, so ask for every id
        // up to the end of this page and keep the slice that belongs to it.
        let wanted = (query.offset as usize + query.limit as usize).clamp(1, MAX_SEARCH);
        let url = if query.text.is_empty() {
            format!("{BASE}/public/modpack/popular/installs/{wanted}")
        } else {
            crate::http::with_query(&format!("{BASE}/public/modpack/search/{wanted}"), "term", &query.text)
        };
        let response = get_json(http, &url).await?;
        let found: FtbSearchResponse = serde_json::from_value(response).map_err(|source| PlatformError::Json { url: url.clone(), source })?;
        let total = found.count.unwrap_or(found.ids.len() as u64);
        let page: Vec<i64> = found.ids.into_iter().skip(query.offset as usize).take(query.limit as usize).collect();
        // The endpoints return ids only, so the page is hydrated with details calls, a few at a time.
        let ids: Vec<String> = page.iter().map(i64::to_string).collect();
        let mut hits = Vec::with_capacity(page.len());
        for chunk in ids.chunks(HYDRATION_CHUNK) {
            let mut calls = Vec::with_capacity(chunk.len());
            for id in chunk {
                calls.push(fetch_pack(http, id));
            }
            for pack in join_all(calls).await.into_iter().flatten() {
                hits.push(pack.into_search_result());
            }
        }
        Ok(SearchPage { hits, total })
    }

    async fn facets(_http: &reqwest::Client, _credential: Option<&str>, _content: ContentType) -> Result<Facets, PlatformError> {
        Ok(Facets::default())
    }

    async fn details(http: &reqwest::Client, _credential: Option<&str>, id: &str, _content: ContentType) -> Result<ContentDetails, PlatformError> {
        Ok(fetch_pack(http, id).await?.into_details())
    }

    async fn versions(
        http: &reqwest::Client,
        _credential: Option<&str>,
        id: &str,
        _content: ContentType,
    ) -> Result<Vec<ContentVersion>, PlatformError> {
        let pack = fetch_pack(http, id).await?;
        Ok(listed_versions(id, pack.versions))
    }

    async fn download(
        http: &reqwest::Client,
        _credential: Option<&str>,
        version: &ContentVersion,
        into: &Path,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<Vec<PathBuf>, PlatformError> {
        let Some(project_id) = version.project_id.as_deref() else {
            return Err(PlatformError::Download {
                url: format!("{BASE}/public/modpack/"),
                source: "the version carries no FTB pack id to fetch its files".into(),
            });
        };
        let url = format!("{BASE}/public/modpack/{project_id}/{}", version.id);
        let response = get_json(http, &url).await?;
        // Flat response — no envelope.
        let version_detail: FtbVersion = serde_json::from_value(response).map_err(|source| PlatformError::Json { url: url.clone(), source })?;

        let mut files = Vec::with_capacity(version_detail.files.len());
        for file in &version_detail.files {
            let (Some(url), false) = (file.address(), file.server_only) else {
                continue;
            };
            let Some(path) = file.relative() else {
                continue;
            };
            files.push(Target {
                url: url.to_string(),
                path: into.join(path?),
                sha1: file.sha1.clone(),
                size: file.size,
                sha256: None,
            });
        }
        download_files(http, files, progress).await
    }

    fn parse_modpack(_archive: &Path) -> Result<Modpack, PlatformError> {
        Err(PlatformError::UnsupportedPlatform {
            platform: Self::NAME,
            action: "modpack archive parsing",
        })
    }
}

/// The loader a version's modloader target names, as `lodestone_loaders` names it. `None` for a version with no modloader
/// target, which is vanilla. A loader the launcher does not install is an error, so the pack is never installed as vanilla.
fn loader_of(version: &FtbVersion) -> Result<Option<&'static str>, PlatformError> {
    let named = version
        .targets
        .iter()
        .find(|target| target.target_type.as_deref() == Some("modloader"))
        .and_then(|target| target.name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let Some(named) = named else {
        return Ok(None);
    };
    let name = named.to_lowercase();
    match ["fabric", "forge", "neoforge", "quilt"].into_iter().find(|known| *known == name) {
        Some(known) => Ok(Some(known)),
        None => Err(PlatformError::UnknownLoader {
            platform: Ftb::NAME,
            loader: named.to_string(),
        }),
    }
}

/// The loader version a version's modloader target pins. A Forge version takes the Minecraft version in front, as the
/// loader's own versions name it.
fn loader_version_of(version: &FtbVersion, loader: Option<&str>, minecraft: &str) -> Option<String> {
    let pinned = version
        .targets
        .iter()
        .find(|target| target.target_type.as_deref() == Some("modloader"))
        .and_then(|target| target.version.clone())?;
    Some(match loader {
        Some("forge") => combined_forge(minecraft, &pinned),
        _ => pinned,
    })
}

/// The installable modpack of one FTB version: its files at their install paths on FTB's CDN, and the
/// Minecraft version, loader and loader version it targets. Reached through `Platform::<Ftb>::modpack`.
pub(crate) async fn modpack(http: &reqwest::Client, version: &ContentVersion) -> Result<Modpack, PlatformError> {
    let Some(project_id) = version.project_id.as_deref() else {
        return Err(PlatformError::Download {
            url: format!("{BASE}/public/modpack/"),
            source: "the version carries no FTB pack id to build the modpack from".into(),
        });
    };
    let pack = fetch_pack(http, project_id).await?;
    let url = format!("{BASE}/public/modpack/{project_id}/{}", version.id);
    let response = get_json(http, &url).await?;
    let detail: FtbVersion = serde_json::from_value(response).map_err(|source| PlatformError::Json { url: url.clone(), source })?;
    modpack_from(pack.name, version, detail)
}

/// The installable modpack of a version, from its record. A file only a server runs is left out. A file FTB gives no
/// address for keeps its CurseForge ids, so the install asks CurseForge for its link, and one with neither is left out.
fn modpack_from(name: String, version: &ContentVersion, detail: FtbVersion) -> Result<Modpack, PlatformError> {
    let (minecraft_versions, _) = version_targets(&detail);
    let mut files = Vec::with_capacity(detail.files.len());
    for file in &detail.files {
        if file.server_only {
            continue;
        }
        let Some(path) = file.relative() else {
            continue;
        };
        let ids = file.curseforge.as_ref().and_then(FtbCurseForge::ids);
        let (url, project_id, file_id) = match (file.address(), ids) {
            (Some(url), _) => (url.to_string(), None, None),
            (None, Some((project, id))) => (String::new(), Some(project), Some(id)),
            (None, None) => continue,
        };
        files.push(ModpackFile {
            path: path?,
            url,
            sha1: file.sha1.clone().filter(|sha1| !sha1.trim().is_empty()),
            size: file.size.filter(|size| *size > 0),
            project_id,
            file_id,
        });
    }
    let minecraft = minecraft_versions.into_iter().next().unwrap_or_default();
    let loader = loader_of(&detail)?;
    let loader_version = loader_version_of(&detail, loader, &minecraft);
    Ok(Modpack {
        name,
        version: Some(version.version_number.clone()),
        minecraft,
        loader,
        loader_version,
        files,
        overrides: None,
        client_overrides: None,
        overrides_skip: Vec::new(),
        archives: Vec::new(),
        skipped: Vec::new(),
    })
}

#[cfg(test)]
#[path = "../tests/ftb.rs"]
mod tests;
