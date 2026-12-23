//! The loader stage. Fabric and Quilt write their profile and its libraries. Forge and NeoForge
//! download their installer and run it. Either way the loader lands in the shared store, and the
//! stage returns the version id the instance will start.

use std::path::Path;

use lodestone_loaders::{self as loaders, LoaderKind, LoaderVersion};
use tokio::sync::mpsc;
use tracing::warn;

use super::ensure;
use super::java::system as system_java;
use crate::app::lang;
use crate::app::pages::library::instance::Loader;

/// Installs `loader_version` of `loader` for Minecraft `mc` into `shared`, and returns the id of
/// the version it wrote. `java` runs the Forge and NeoForge installers, and their output goes to
/// `lines` as it arrives.
pub(crate) async fn install(
    shared: &Path,
    mc: &str,
    loader: Loader,
    loader_version: &str,
    java: &Path,
    game_major: u32,
    lines: Option<&mpsc::Sender<String>>,
) -> Result<String, String> {
    match loader {
        Loader::Vanilla => Err(lang::t("install.loader.vanilla").to_owned()),
        Loader::Fabric => run::<loaders::Fabric>(shared, mc, loader_version, java, game_major, lines).await,
        // Forge before Minecraft 1.5.2 has no installer to run, so the install says so instead of failing on a download.
        Loader::Forge if !loaders::forge_has_installer(mc) => Err(lang::t_with("install.loader.forge_no_installer", &[("mc", mc)])),
        Loader::Forge => run::<loaders::Forge>(shared, mc, loader_version, java, game_major, lines).await,
        Loader::Quilt => run::<loaders::Quilt>(shared, mc, loader_version, java, game_major, lines).await,
        Loader::NeoForge => run::<loaders::NeoForge>(shared, mc, loader_version, java, game_major, lines).await,
    }
}

/// Finds the build the modal chose among the loader's builds for `mc`, and installs it. An installer whose processors
/// write files that fail their checks runs once more on the system Java, when that is at least `game_major`, and then once
/// without those checks, so a machine whose zlib compresses differently can still install.
async fn run<K: LoaderKind>(
    shared: &Path,
    mc: &str,
    loader_version: &str,
    java: &Path,
    game_major: u32,
    lines: Option<&mpsc::Sender<String>>,
) -> Result<String, String> {
    // Builds of one Minecraft version write the same processor outputs into the shared folder, so only one installer
    // runs at a time. The version lock keeps a download from replacing a file the installer reads.
    let _version = ensure::lock(format!("version:{mc}")).await;
    let _loader = ensure::lock("loader".to_string()).await;
    let handle = loaders::Loader::<K>::new();
    let version = find_build(&handle, mc, loader_version).await?;
    let failure = match handle.install(&version, shared, java, lines, None).await {
        Ok(installed) => return Ok(installed.id),
        Err(error) => error,
    };
    if !failure.is_output_mismatch() {
        return Err(failure.to_string());
    }
    // The files the processors build depend on the zlib of the Java that runs them. Another Java may build the ones the
    // installer expects, so that is tried first.
    if let Some(system) = system_java(game_major).await {
        say(lines, "install.loader.system_java").await;
        match handle.install(&version, shared, &system.program, lines, None).await {
            Ok(installed) => return Ok(installed.id),
            Err(error) if error.is_output_mismatch() => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    warn!(
        "{} {} builds files with other hashes on this Java, so they are not checked",
        K::NAME,
        version.version
    );
    say(lines, "install.loader.unchecked").await;
    handle
        .install_unchecked(&version, shared, java, lines, None)
        .await
        .map(|installed| installed.id)
        .map_err(|error| error.to_string())
}

/// The listed build of the loader for Minecraft `mc` that `loader_version` names, or the message that says there is none. The
/// message names the newest build the loader does list for that version, or says that it lists none, so it can be acted on.
pub(crate) async fn find_build<K: LoaderKind>(handle: &loaders::Loader<K>, mc: &str, loader_version: &str) -> Result<LoaderVersion, String> {
    if let Some(build) = handle.find_build(mc, loader_version).await.map_err(|error| error.to_string())? {
        return Ok(build);
    }
    // The list was just read, so a failure to read it again only leaves the newest build out of the message.
    let newest = handle.newest_build(mc).await.ok().flatten();
    Err(unavailable(
        K::NAME,
        loader_version,
        mc,
        newest.as_ref().map(|build| build.version.as_str()),
    ))
}

/// Why a loader build cannot be installed: the loader lists no build by that name for the Minecraft version. `newest` is the
/// newest build it does list for it, when it lists any.
fn unavailable(loader: &str, version: &str, mc: &str, newest: Option<&str>) -> String {
    let named = [("loader", loader), ("version", version), ("mc", mc)];
    match newest {
        Some(newest) => {
            let unavailable = lang::t_with("install.loader.unavailable", &named);
            let hint = lang::t_with("install.loader.newest", &[("loader", loader), ("newest", newest)]);
            format!("{unavailable}. {hint}")
        }
        None => lang::t_with("install.loader.none_for_minecraft", &named),
    }
}

/// Tells the install's observer what happens next, from the catalogue key `key`.
async fn say(lines: Option<&mpsc::Sender<String>>, key: &'static str) {
    if let Some(lines) = lines {
        let _ = lines.send(lang::t(key).to_owned()).await;
    }
}

#[cfg(test)]
#[path = "../../../tests/app/install/loader.rs"]
mod tests;
