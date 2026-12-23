//! NeoForge loader — the NeoForged maven versions API.
//!
//! NeoForge publishes two maven artifacts. `neoforge` holds every Minecraft version from 1.20.2 on, and its versions carry
//! the Minecraft version. `forge` holds the first NeoForge, for Minecraft 1.20.1, which was still named as Forge names its
//! builds: `1.20.1-47.1.106`. Those builds are listed here by their own number, `47.1.106`, as modpacks name them.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use simple_download_utility::DownloadProgress;
use tokio::sync::mpsc::Sender;

use crate::LoaderKind;
use crate::error::LoaderError;
use crate::forge;
use crate::http::{download_installer, get_json};
use crate::install::{
    InstalledVersion, finished_install, installer_jar, installer_marker, record_install, rename_version, run_client_installer, seed_launcher_profiles,
};
use crate::meta::{LoaderVersion, ModInfo};
use crate::mod_info;
use crate::sealed;

/// Marker for the NeoForge loader (https://neoforged.net).
pub struct NeoForge;

const VERSIONS_URL: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
const MAVEN_BASE: &str = "https://maven.neoforged.net/releases/net/neoforged/neoforge";
/// The artifact of the first NeoForge, for [`LEGACY_MINECRAFT`] only.
const LEGACY_VERSIONS_URL: &str = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/forge";
const LEGACY_MAVEN_BASE: &str = "https://maven.neoforged.net/releases/net/neoforged/forge";
/// The one Minecraft version the first NeoForge was made for.
pub(crate) const LEGACY_MINECRAFT: &str = "1.20.1";
/// The flag that makes the NeoForge installer write a client.
const CLIENT_FLAG: &str = "--install-client";

/// The Minecraft version a build of the `neoforge` artifact is for, which its own version carries:
///
/// - `21.1.95` is for `1.21.1`, and `21.0.167` for `1.21`.
/// - `26.1.2.130` is for `26.1.2`, and `26.1.0.19-beta` for `26.1`.
/// - `26.1.0.0-alpha.1+snapshot-1` is for `26.1-snapshot-1`.
/// - `0.25w14craftmine.5-beta` is for the snapshot `25w14craftmine`.
pub fn minecraft_of(version: &str) -> Option<String> {
    let (version, tag) = match version.split_once('+') {
        Some((version, tag)) => (version, Some(tag)),
        None => (version, None),
    };
    let mut parts = version.split(['.', '-']);
    let (major, minor) = (parts.next()?, parts.next()?);
    if major == "0" {
        return Some(minor.to_string());
    }
    let number: u32 = major.parse().ok()?;
    // From 26 on, Minecraft dropped the leading `1.` and NeoForge takes all three of its numbers.
    let release = if number < 26 {
        match minor {
            "0" => format!("1.{major}"),
            _ => format!("1.{major}.{minor}"),
        }
    } else {
        match parts.next()? {
            "0" => format!("{major}.{minor}"),
            patch => format!("{major}.{minor}.{patch}"),
        }
    };
    Some(match tag {
        Some(tag) => format!("{release}-{tag}"),
        None => release,
    })
}

/// Whether a build is a release. NeoForge marks every other one with a suffix: `-beta`, `-alpha.1+snapshot-1`, `-rc`.
fn is_stable(version: &str) -> bool {
    !version.contains('-')
}

/// The versions API's envelope: `{ "isSnapshot": bool, "versions": [...] }`.
#[derive(Debug, Deserialize)]
struct NeoForgeVersions {
    #[serde(default)]
    #[allow(dead_code)] // part of the API's shape; surfaced as a whole via `versions`
    is_snapshot: bool,
    versions: Vec<String>,
}

async fn fetch_versions(http: &reqwest::Client, url: &str) -> Result<Vec<String>, LoaderError> {
    let json = get_json(http, url).await?;
    serde_json::from_value::<NeoForgeVersions>(json)
        .map(|versions| versions.versions)
        .map_err(|source| LoaderError::Json {
            url: url.to_string(),
            source,
        })
}

/// The builds of the `neoforge` artifact, each bound to its Minecraft version.
async fn modern_builds(http: &reqwest::Client) -> Result<Vec<LoaderVersion>, LoaderError> {
    let versions = fetch_versions(http, VERSIONS_URL).await?;
    Ok(versions
        .into_iter()
        .map(|version| {
            let (minecraft, stable) = (minecraft_of(&version), is_stable(&version));
            LoaderVersion::new(version, minecraft, stable)
        })
        .collect())
}

/// The builds of the first NeoForge, by their own number.
async fn legacy_builds(http: &reqwest::Client) -> Result<Vec<LoaderVersion>, LoaderError> {
    let versions = fetch_versions(http, LEGACY_VERSIONS_URL).await?;
    Ok(versions.iter().filter_map(|version| legacy_build(version)).collect())
}

/// One build of the first NeoForge. The maven lists one version without its Minecraft version, and serves no installer for it.
fn legacy_build(listed: &str) -> Option<LoaderVersion> {
    let build = listed.strip_prefix(LEGACY_MINECRAFT)?.strip_prefix('-')?;
    Some(LoaderVersion::new(build, Some(LEGACY_MINECRAFT.to_string()), true))
}

fn artifact_urls(version: &str, minecraft: &str) -> [(String, PathBuf); 2] {
    let (base, artifact, version) = if minecraft == LEGACY_MINECRAFT {
        (LEGACY_MAVEN_BASE, "forge", format!("{LEGACY_MINECRAFT}-{version}"))
    } else {
        (MAVEN_BASE, "neoforge", version.to_string())
    };
    ["installer", "universal"].map(|classifier| {
        let file = format!("{artifact}-{version}-{classifier}.jar");
        // The first NeoForge names its files as Forge does, so they are saved under NeoForge's name and never mistaken for Forge's.
        let saved = format!("neoforge-{version}-{classifier}.jar");
        (format!("{base}/{version}/{file}"), PathBuf::from(saved))
    })
}

impl NeoForge {
    /// Installs `version`. With `checked` off, the installer does not check the files its processors build.
    #[allow(clippy::too_many_arguments)]
    async fn install_with(
        http: &reqwest::Client,
        version: &LoaderVersion,
        game_dir: &Path,
        java: &Path,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
        checked: bool,
    ) -> Result<InstalledVersion, LoaderError> {
        let Some(minecraft) = version.minecraft.as_deref() else {
            return Err(LoaderError::MinecraftVersionUnknown {
                version: version.version.clone(),
            });
        };
        let marker = installer_marker(game_dir, Self::NAME, minecraft, &version.version);
        if let Some(finished) = finished_install(game_dir, &marker) {
            return Ok(finished);
        }
        let jars = Self::download_client(http, version, &game_dir.join("libraries"), progress).await?;
        let Some(installer) = installer_jar(&jars) else {
            return Err(LoaderError::InstallerMissing { loader: Self::NAME });
        };
        seed_launcher_profiles(game_dir)?;
        let legacy = minecraft == LEGACY_MINECRAFT;
        let flag = if legacy { forge::CLIENT_FLAG } else { CLIENT_FLAG };
        let mut installed = run_client_installer(Self::NAME, minecraft, java, installer, flag, game_dir, lines, checked).await?;
        if legacy {
            // The first NeoForge calls its version `1.20.1-forge-47.1.28`, which some Forge builds are called too.
            installed = rename_version(game_dir, &installed, &format!("{minecraft}-neoforge-{}", version.version))?;
        }
        record_install(&marker, &installed)?;
        Ok(installed)
    }
}

impl sealed::Sealed for NeoForge {}
impl LoaderKind for NeoForge {
    const NAME: &'static str = "neoforge";
    const SUPPORTS_MOD_INFO: bool = true;

    async fn list_versions(http: &reqwest::Client) -> Result<Vec<LoaderVersion>, LoaderError> {
        let mut builds = legacy_builds(http).await?;
        builds.extend(modern_builds(http).await?);
        Ok(builds)
    }

    async fn versions_for_minecraft(http: &reqwest::Client, minecraft: &str) -> Result<Vec<LoaderVersion>, LoaderError> {
        if minecraft == LEGACY_MINECRAFT {
            return legacy_builds(http).await;
        }
        let mut builds = modern_builds(http).await?;
        builds.retain(|build| build.minecraft.as_deref() == Some(minecraft));
        Ok(builds)
    }

    /// The version without the Minecraft version some launchers put in front of it: `1.20.1-47.1.106` is `47.1.106`.
    fn build_key<'a>(minecraft: &str, version: &'a str) -> &'a str {
        version.strip_prefix(minecraft).and_then(|rest| rest.strip_prefix('-')).unwrap_or(version)
    }

    async fn download_client(
        http: &reqwest::Client,
        version: &LoaderVersion,
        into: &Path,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<Vec<PathBuf>, LoaderError> {
        let Some(minecraft) = version.minecraft.as_deref() else {
            return Err(LoaderError::MinecraftVersionUnknown {
                version: version.version.clone(),
            });
        };
        let [installer, universal] = artifact_urls(&version.version, minecraft).map(|(url, name)| (url, into.join(name)));
        download_installer(http, installer, universal, progress).await
    }

    async fn install(
        http: &reqwest::Client,
        version: &LoaderVersion,
        game_dir: &Path,
        java: &Path,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<InstalledVersion, LoaderError> {
        Self::install_with(http, version, game_dir, java, lines, progress, true).await
    }

    async fn install_unchecked(
        http: &reqwest::Client,
        version: &LoaderVersion,
        game_dir: &Path,
        java: &Path,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<InstalledVersion, LoaderError> {
        Self::install_with(http, version, game_dir, java, lines, progress, false).await
    }

    fn extract_mod_info(jar: &Path) -> Result<ModInfo, LoaderError> {
        mod_info::extract(jar)
    }
}

#[cfg(test)]
#[path = "../tests/neoforge.rs"]
mod tests;
