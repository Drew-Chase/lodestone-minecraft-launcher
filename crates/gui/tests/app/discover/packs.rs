//! Tests for `discover/packs.rs`. The pack matrix reads real packs from the platforms, so it is ignored by default and run by
//! hand with `just pack-matrix`.

use std::fmt::Write as _;
use std::path::PathBuf;

use lodestone_platforms::{SearchQuery, SearchSort};

use super::*;
use crate::app::discover::{pick_version, run_search};
use crate::app::install::loader::find_build;
use crate::app::install::pack::{loader_of, payload_of};
use crate::app::pages::library::instance::Loader;

/// The platforms the matrix reads when `LODESTONE_PACK_SOURCES` names none.
const DEFAULT_SOURCES: &str = "technic,atlauncher,ftb";
/// How many of each platform's most popular packs the matrix reads when `LODESTONE_PACK_LIMIT` names no number.
const DEFAULT_LIMIT: u32 = 12;

/// How many of a pack's downloads are asked for, to see that their addresses answer.
const SAMPLED: usize = 3;

/// The name of the listed build an install of `loader_version` would take, or the message the install would end with.
async fn listed_build(mc: &str, loader: Loader, loader_version: &str) -> Result<String, String> {
    use lodestone_loaders::{self as loaders, LoaderKind};

    async fn named<K: LoaderKind>(mc: &str, loader_version: &str) -> Result<String, String> {
        find_build(&loaders::Loader::<K>::new(), mc, loader_version)
            .await
            .map(|build| build.version)
    }
    match loader {
        Loader::Vanilla => Ok("vanilla".to_string()),
        Loader::Fabric => named::<loaders::Fabric>(mc, loader_version).await,
        Loader::Forge => named::<loaders::Forge>(mc, loader_version).await,
        Loader::Quilt => named::<loaders::Quilt>(mc, loader_version).await,
        Loader::NeoForge => named::<loaders::NeoForge>(mc, loader_version).await,
    }
}

/// One pack's row of the report.
struct Row {
    source: Source,
    pack: String,
    release: String,
    minecraft: String,
    loader: String,
    /// The listed build the install would take, or why the pack cannot be installed.
    outcome: Result<String, String>,
    /// What the install would fetch: its files, its archives, and the files it leaves out.
    contents: String,
    /// Set when the install refuses the pack on purpose, with a message that says why. It is not counted as a problem.
    refused: bool,
}

/// Asks for a few of the pack's downloads, the first, the middle one and the last, and reads only how each answers. Returns
/// the first address that does not answer with a success, with what it answered. The request is the plain GET a download
/// makes: CurseForge's CDN answers 404 to a request for part of a file.
async fn unreachable_download(urls: &[&str]) -> Option<String> {
    let client = lodestone_net::client();
    let picks = [0, urls.len() / 2, urls.len().saturating_sub(1)];
    let mut asked: Vec<&str> = Vec::new();
    for url in picks.into_iter().filter_map(|index| urls.get(index).copied()).take(SAMPLED) {
        if asked.contains(&url) {
            continue;
        }
        asked.push(url);
        match client.get(url).send().await {
            Ok(response) if response.status().is_success() => {}
            Ok(response) => return Some(format!("{url} answered {}", response.status())),
            Err(error) => return Some(format!("{url} did not answer: {error}")),
        }
    }
    None
}

/// Where the matrix keeps the packs it reads and writes its report: `target/tmp/pack-matrix`.
fn work_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp/pack-matrix")
}

/// The platforms to read, from `LODESTONE_PACK_SOURCES` (their keys, separated by commas).
fn sources() -> Vec<Source> {
    let named = std::env::var("LODESTONE_PACK_SOURCES").unwrap_or_else(|_| DEFAULT_SOURCES.to_string());
    named
        .split(',')
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(|key| Source::from_key(key).unwrap_or_else(|| panic!("{key} is not a platform")))
        .collect()
}

/// How many packs of each platform to read, from `LODESTONE_PACK_LIMIT`.
fn limit() -> u32 {
    std::env::var("LODESTONE_PACK_LIMIT")
        .ok()
        .and_then(|limit| limit.parse().ok())
        .unwrap_or(DEFAULT_LIMIT)
}

/// Reads one pack the way an install from the Discover page does, up to the point where the downloads would start: the
/// default release, the modpack it is, and the listed loader build it names.
async fn read_pack(source: Source, id: &str, name: &str) -> Row {
    let mut row = Row {
        source,
        pack: name.to_string(),
        release: String::new(),
        minecraft: String::new(),
        loader: String::new(),
        outcome: Ok(String::new()),
        contents: String::new(),
        refused: false,
    };
    let versions = match versions_of(source, ContentType::Modpack, id).await {
        Ok(versions) => versions,
        Err(error) => {
            row.outcome = Err(format!("listing its releases: {error}"));
            return row;
        }
    };
    let Some(version) = pick_version(versions, &[]) else {
        row.outcome = Err("it lists no release".to_string());
        return row;
    };
    row.release = version.version_number.clone();
    // A Technic zip pack is its whole instance in one archive, often several hundred megabytes, so it is read only when asked.
    if source == Source::Technic && !version.files.is_empty() && std::env::var_os("LODESTONE_PACK_ZIPS").is_none() {
        row.outcome = Ok("zip pack, not read (set LODESTONE_PACK_ZIPS=1)".to_string());
        return row;
    }
    let shared = work_folder()
        .join(source.key())
        .join(crate::app::shared_library::download_folder(source.key(), id, &version.id));
    let modpack = match pack_of_release(source, name, &version, &shared).await {
        Ok((modpack, _)) => modpack,
        Err(error) => {
            row.outcome = Err(format!("reading the pack: {error}"));
            return row;
        }
    };
    row.minecraft = modpack.minecraft.clone();
    let loader = loader_of(modpack.loader);
    row.loader = match &modpack.loader_version {
        Some(version) => format!("{} {version}", loader.label()),
        None => loader.label().to_string(),
    };
    row.outcome = match (loader, modpack.loader_version.as_deref()) {
        _ if modpack.minecraft.trim().is_empty() => Err("it names no Minecraft version".to_string()),
        (Loader::Vanilla, _) => Ok("vanilla".to_string()),
        (_, None) => Err(lang::t("install.loader.choose_version").to_string()),
        // The install refuses Forge from before its installers, and says so.
        (Loader::Forge, Some(_)) if !lodestone_loaders::forge_has_installer(&modpack.minecraft) => {
            row.refused = true;
            Err(lang::t_with("install.loader.forge_no_installer", &[("mc", modpack.minecraft.as_str())]))
        }
        (loader, Some(version)) => listed_build(&modpack.minecraft, loader, version).await,
    };
    if row.outcome.is_err() {
        return row;
    }
    // The payload is what the install fetches: the pack's files with their links resolved, and its archives.
    let payload = match payload_of(&modpack, None, Some(source)).await {
        Ok(payload) => payload,
        Err(error) => {
            row.outcome = Err(format!("resolving its files: {error}"));
            return row;
        }
    };
    let remote: Vec<&str> = payload
        .unpacks
        .iter()
        .filter_map(|unpack| match &unpack.origin {
            crate::app::install::modpack::Origin::Remote { url, .. } => Some(url.as_str()),
            _ => None,
        })
        .collect();
    row.contents = format!(
        "{} files, {} archives, {} left out",
        payload.files.len(),
        remote.len(),
        payload.skipped.len()
    );
    if let Some(file) = payload.files.iter().find(|file| file.url.is_empty()) {
        row.outcome = Err(format!("{} has no download address", file.path));
        return row;
    }
    let urls: Vec<&str> = payload.files.iter().map(|file| file.url.as_str()).chain(remote).collect();
    if let Some(problem) = unreachable_download(&urls).await {
        row.outcome = Err(problem);
    }
    row
}

/// How many packs cannot be installed and are not refused on purpose.
fn problems(rows: &[Row]) -> usize {
    rows.iter().filter(|row| row.outcome.is_err() && !row.refused).count()
}

/// The report as a Markdown table, with the count of packs that cannot be installed under it.
fn report(rows: &[Row]) -> String {
    let mut text = String::from("| Platform | Pack | Release | Minecraft | Loader | Fetches | Result |\n|---|---|---|---|---|---|---|\n");
    for row in rows {
        let result = match &row.outcome {
            Ok(build) => format!("ok: {build}"),
            Err(error) if row.refused => format!("refused: {}", error.replace('\n', " ").replace('|', "/")),
            Err(error) => format!("**FAILED** {}", error.replace('\n', " ").replace('|', "/")),
        };
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} | {} | {} | {result} |",
            row.source.name(),
            row.pack.replace('|', "/"),
            row.release,
            row.minecraft,
            row.loader,
            row.contents
        );
    }
    let refused = rows.iter().filter(|row| row.refused).count();
    let _ = writeln!(
        text,
        "\n{} packs read, {} problems, {refused} refused on purpose.",
        rows.len(),
        problems(rows)
    );
    text
}

/// Reads the most popular packs of each platform as an install would, and reports the ones that cannot be installed. Nothing
/// is installed. A pack's archive is downloaded only where its platform gives the pack as one.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "reads real packs from the platforms; run with `just pack-matrix`"]
async fn pack_matrix() {
    let mut rows = Vec::new();
    for source in sources() {
        let query = SearchQuery {
            sort: SearchSort::Popular,
            limit: limit(),
            ..SearchQuery::new(ContentType::Modpack)
        };
        let hits = match run_search(source, query).await.0 {
            Ok(page) => page.hits,
            Err(error) => panic!("searching {} failed: {error}", source.name()),
        };
        // One pack at a time: the platforms turn away bursts of requests.
        for hit in hits {
            let row = read_pack(source, &hit.id, &hit.name).await;
            match &row.outcome {
                Ok(build) => println!("{} | {} {} | {build} | {}", source.name(), row.pack, row.release, row.contents),
                Err(error) if row.refused => println!("{} | {} {} | refused: {error}", source.name(), row.pack, row.release),
                Err(error) => println!("{} | {} {} | FAILED: {error}", source.name(), row.pack, row.release),
            }
            rows.push(row);
        }
    }
    let text = report(&rows);
    let folder = work_folder();
    std::fs::create_dir_all(&folder).expect("the report's folder is made");
    std::fs::write(folder.join("report.md"), &text).expect("the report is written");
    println!("\n{text}");
    let problems = problems(&rows);
    assert_eq!(
        problems,
        0,
        "{problems} packs cannot be installed; see {}",
        folder.join("report.md").display()
    );
}

#[test]
fn a_resolved_file_keeps_the_folder_its_pack_names() {
    assert_eq!(folder_of("resourcepacks/faithful.zip"), "resourcepacks");
    assert_eq!(folder_of("mods/ic2/addon.jar"), "mods/ic2");
    assert_eq!(folder_of(""), "mods", "a CurseForge manifest gives no path");
    assert_eq!(folder_of("loose.jar"), "mods");
}
