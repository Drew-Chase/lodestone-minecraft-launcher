//! Forge loader — `files.minecraftforge.net`'s maven-metadata.json.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use simple_download_utility::DownloadProgress;
use tokio::sync::mpsc::Sender;

use crate::LoaderKind;
use crate::error::LoaderError;
use crate::forge_profile::{self, Layout};
use crate::http::{download_installer, get_json};
use crate::install::{
    InstalledVersion, finished_install, installer_jar, installer_marker, record_install, run_client_installer, seed_launcher_profiles,
};
use crate::meta::{LoaderVersion, ModInfo};
use crate::mod_info;
use crate::sealed;

/// Marker for the MinecraftForge loader (https://files.minecraftforge.net).
pub struct Forge;

const METADATA_URL: &str = "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json";
const MAVEN_BASE: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
/// The flag that makes the Forge installer write a client.
pub(crate) const CLIENT_FLAG: &str = "--installClient";

/// The Minecraft version embedded at the front of a combined forge version:
/// `"1.21.1-52.1.20"` → `"1.21.1"`, `"1.7.10-10.13.4.1614-1.7.10"` → `"1.7.10"`
/// (the split is on the *first* dash, so suffixed builds stay intact).
fn minecraft_from_combined(version: &str) -> Option<String> {
    version.split_once('-').map(|(minecraft, _)| minecraft.to_string())
}

async fn fetch_index(http: &reqwest::Client) -> Result<BTreeMap<String, Vec<String>>, LoaderError> {
    let json = get_json(http, METADATA_URL).await?;
    serde_json::from_value(json).map_err(|source| LoaderError::Json {
        url: METADATA_URL.to_string(),
        source,
    })
}

/// The maven artifacts that exist for every forge build, across all eras. The
/// `client.jar` is produced by the installer at install time and is not
/// published, so it is not fetched here.
fn artifact_urls(version: &str) -> [(String, PathBuf); 2] {
    let installer = format!("forge-{version}-installer.jar");
    let universal = format!("forge-{version}-universal.jar");
    [
        (format!("{MAVEN_BASE}/{version}/{installer}"), PathBuf::from(installer)),
        (format!("{MAVEN_BASE}/{version}/{universal}"), PathBuf::from(universal)),
    ]
}

impl Forge {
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
        // The builds before 1.12.2 have an installer with no client flag, so the profile is installed without running it.
        let installed = match forge_profile::layout(installer.clone()).await? {
            Layout::VersionInfo => forge_profile::install(http, installer, game_dir, lines, progress).await?,
            Layout::Processors => {
                seed_launcher_profiles(game_dir)?;
                run_client_installer(Self::NAME, minecraft, java, installer, CLIENT_FLAG, game_dir, lines, checked).await?
            }
        };
        record_install(&marker, &installed)?;
        Ok(installed)
    }
}

impl sealed::Sealed for Forge {}
impl LoaderKind for Forge {
    const NAME: &'static str = "forge";
    const SUPPORTS_MOD_INFO: bool = true;

    async fn list_versions(http: &reqwest::Client) -> Result<Vec<LoaderVersion>, LoaderError> {
        let index = fetch_index(http).await?;
        Ok(index
            .into_values()
            .flatten()
            .map(|version| LoaderVersion::new(version.clone(), minecraft_from_combined(&version), true))
            .collect())
    }

    async fn versions_for_minecraft(http: &reqwest::Client, minecraft: &str) -> Result<Vec<LoaderVersion>, LoaderError> {
        let index = fetch_index(http).await?;
        Ok(index
            .get(minecraft)
            .into_iter()
            .flatten()
            .map(|version| LoaderVersion::new(version.clone(), Some(minecraft.to_string()), true))
            .collect())
    }

    /// The build number alone: `1.7.10-10.13.4.1614-1.7.10` is `10.13.4.1614`. Old builds carry the name of a branch at the
    /// end, which packs leave out, and no Minecraft version lists one build number twice.
    fn build_key<'a>(minecraft: &str, version: &'a str) -> &'a str {
        let build = version.strip_prefix(minecraft).and_then(|rest| rest.strip_prefix('-')).unwrap_or(version);
        build.split_once('-').map_or(build, |(number, _)| number)
    }

    async fn download_client(
        http: &reqwest::Client,
        version: &LoaderVersion,
        into: &Path,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<Vec<PathBuf>, LoaderError> {
        if version.minecraft.is_none() {
            return Err(LoaderError::MinecraftVersionUnknown {
                version: version.version.clone(),
            });
        }
        let [installer, universal] = artifact_urls(&version.version).map(|(url, name)| (url, into.join(name)));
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
#[path = "../tests/forge.rs"]
mod tests;
