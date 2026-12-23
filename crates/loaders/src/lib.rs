//! # lodestone_loaders
//!
//! One crate, one struct, every loader: [`Loader`] parameterized by a marker kind —
//! [`Fabric`], [`Forge`], [`NeoForge`], [`Quilt`], [`Vanilla`] — all with the same
//! function surface.
//!
//! ```no_run
//! # async fn demo() -> Result<(), lodestone_loaders::LoaderError> {
//! use lodestone_loaders::{Loader, Quilt};
//!
//! let loader = Loader::<Quilt>::new();
//! let versions = loader.versions_for_minecraft("1.21.1").await?;
//! let latest = versions.first().expect("quilt has 1.21.1 builds");
//! let files = loader.download_client(latest, "instance-dir/libraries", None).await?;
//! let info = loader.extract_mod_info("mods/my-mod.jar")?;
//! println!("{} {} by {:?}", info.id, info.version.as_deref().unwrap_or("?"), info.authors);
//! # Ok(())
//! # }
//! ```
//!
//! ## Hard rules
//!
//! - **Standalone leaf crate.** Zero path dependencies on workspace siblings; only
//!   `crates/gui` links to workspace crates.
//! - **Async, tokio-based** — iced `Task`s await it directly.
//! - **Dumb about instances, smart about loader ecosystems.** It never writes instance
//!   profiles, never launches the game, and never talks to content platforms.
//! - **Wheels are not reinvented**: vanilla goes through `piston-mc`, downloads go
//!   through `simple_download_utility`, and mod metadata goes through `modcrawl` — see
//!   the wheel audit in `DESIGN.md`. Only the loader meta-API bindings and
//!   `quilt.mod.json` are implemented here, because nothing upstream covers them.
//!
//! ## What this crate does
//!
//! - List a loader's versions (`list_versions`)
//! - Get versions for a Minecraft version (`versions_for_minecraft`)
//! - Download a loader version's client libraries (`download_client`)
//! - Install a loader version into a game folder (`install`): the version JSON under
//!   `versions/`, the libraries under `libraries/`, and the installer run for Forge and
//!   NeoForge. Forge builds before 1.12.2 have no installer that runs headless, so their
//!   profile is installed without one.
//! - Extract mod information from a jar (`extract_mod_info`)
//!
//! ## What this crate does NOT do
//!
//! - Launch the game (see `lodestone_launch`)
//! - Install vanilla (gui installs it through piston-mc)
//! - Download or manage mods (see the platform crates)
//! - Authenticate (see `auth`)

#![deny(missing_docs)]
#![forbid(unsafe_code)]

mod error;
mod fabric;
mod forge;
mod forge_profile;
mod http;
mod install;
mod lookup;
mod meta;
mod mod_info;
pub mod mojang;
mod neoforge;
mod quilt;
pub mod server;
mod unchecked;
mod vanilla;

pub use error::LoaderError;
pub use fabric::Fabric;
pub use forge::Forge;
pub use forge::has_installer as forge_has_installer;
pub use http::set_concurrency as set_download_concurrency;
pub use install::InstalledVersion;
pub use meta::{LoaderVersion, ModDependency, ModDependencyKind, ModInfo};
pub use neoforge::NeoForge;
pub use neoforge::minecraft_of as neoforge_minecraft;
pub use quilt::Quilt;
pub use simple_download_utility::DownloadProgress;
pub use vanilla::Vanilla;

use std::future::Future;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc::Sender;

/// Sealed: the five marker types in this crate are the only implementations.
mod sealed {
    pub trait Sealed {}
}

/// Per-kind behavior behind the uniform [`Loader`] surface.
///
/// Sealed on purpose: adding a loader is a change to this crate (new submodule, new
/// marker, new `impl`), never to downstream code — downstream only ever names
/// `Loader<SomeKind>`.
pub trait LoaderKind: sealed::Sealed + Send + Sync + 'static {
    /// Lowercase loader name, e.g. `"fabric"`.
    const NAME: &'static str;
    /// Whether jars of this ecosystem carry client-mod metadata.
    const SUPPORTS_MOD_INFO: bool;

    /// Every version the loader's source currently lists.
    fn list_versions(http: &reqwest::Client) -> impl Future<Output = Result<Vec<LoaderVersion>, LoaderError>> + Send;

    /// The loader versions available for one Minecraft version.
    fn versions_for_minecraft(http: &reqwest::Client, minecraft: &str) -> impl Future<Output = Result<Vec<LoaderVersion>, LoaderError>> + Send;

    /// Downloads the loader version's client-side libraries into `into` and returns
    /// their paths. Progress events flow through `progress` when given.
    fn download_client(
        http: &reqwest::Client,
        version: &LoaderVersion,
        into: &Path,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> impl Future<Output = Result<Vec<PathBuf>, LoaderError>> + Send;

    /// Installs `version` into `game_dir`: writes its version JSON under `versions/`,
    /// fetches its libraries into `libraries/`, and runs the loader's installer where it
    /// has one. `java` runs installers, and `lines` receives the installer's output.
    fn install(
        http: &reqwest::Client,
        version: &LoaderVersion,
        game_dir: &Path,
        java: &Path,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> impl Future<Output = Result<InstalledVersion, LoaderError>> + Send;

    /// The same install, without checking the files the installer's processors build against the hashes it lists. For an
    /// installer that failed with [`LoaderError::is_output_mismatch`]. A loader that runs no installer installs as usual.
    fn install_unchecked(
        http: &reqwest::Client,
        version: &LoaderVersion,
        game_dir: &Path,
        java: &Path,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> impl Future<Output = Result<InstalledVersion, LoaderError>> + Send {
        Self::install(http, version, game_dir, java, lines, progress)
    }

    /// The build the loader recommends for `minecraft`, as it is listed, when the loader recommends one. Only Forge does.
    fn recommended(_http: &reqwest::Client, _minecraft: &str) -> impl Future<Output = Result<Option<String>, LoaderError>> + Send {
        async { Ok(None) }
    }

    /// The part of a build's version that tells it apart among the builds for `minecraft`. Modpacks and other launchers name
    /// a build by it, with or without the Minecraft version its own source writes around it.
    fn build_key<'a>(_minecraft: &str, version: &'a str) -> &'a str {
        version
    }

    /// Extracts mod metadata from a jar file. The detected format wins:
    /// `ModInfo.loader` reports what was actually found, never the requested kind.
    fn extract_mod_info(jar: &Path) -> Result<ModInfo, LoaderError>;
}

/// The single behavioral struct of this crate: a loader handle for one kind.
///
/// The kind marker is a zero-sized type ([`Fabric`], [`Forge`], [`NeoForge`], [`Quilt`],
/// [`Vanilla`]); every kind shares the identical function surface. Constructing,
/// cloning, and storing the handle is cheap — the [`reqwest::Client`] inside is
/// connection-pooled and meant to be reused.
///
/// Launching the same kind from several handles is legal and stateless: no globals,
/// no statics, no interior mutability.
pub struct Loader<K: LoaderKind> {
    http: reqwest::Client,
    kind: PhantomData<fn() -> K>,
}

impl<K: LoaderKind> Default for Loader<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: LoaderKind> Loader<K> {
    /// Creates a loader handle with a default [`reqwest::Client`].
    pub fn new() -> Self {
        Self {
            http: lodestone_net::client(),
            kind: PhantomData,
        }
    }

    /// Creates a loader handle around a preconfigured client (timeouts, proxy, …).
    pub fn with_client(http: reqwest::Client) -> Self {
        Self { http, kind: PhantomData }
    }

    /// Every version the loader's source currently lists.
    pub async fn list_versions(&self) -> Result<Vec<LoaderVersion>, LoaderError> {
        K::list_versions(&self.http).await
    }

    /// The loader versions available for one Minecraft version.
    pub async fn versions_for_minecraft(&self, minecraft: &str) -> Result<Vec<LoaderVersion>, LoaderError> {
        K::versions_for_minecraft(&self.http, minecraft).await
    }

    /// The listed build for `minecraft` that `wanted` names, or `None` when there is none. An exact name wins. Otherwise it
    /// is the build `wanted` means as a modpack or another launcher writes it:
    ///
    /// - `10.13.4.1614` finds `1.7.10-10.13.4.1614-1.7.10`, since packs leave out what the loader writes around a number.
    /// - `forge-47.2.0`, `1.20.1-forge-47.2.0` and `1.21.1-52.1.0:universal` find the builds they name.
    /// - `latest` is the newest build, and `recommended` the one the loader recommends, or the newest when it recommends none.
    /// - `26.4.0.16` finds `26.4.0.16-beta` when no release has that number, since packs leave the tag out too.
    pub async fn find_build(&self, minecraft: &str, wanted: &str) -> Result<Option<LoaderVersion>, LoaderError> {
        let mut builds = self.versions_for_minecraft(minecraft).await?;
        if let Some(named) = lookup::Named::of(wanted) {
            let recommended = match named {
                lookup::Named::Recommended => K::recommended(&self.http, minecraft).await?,
                lookup::Named::Latest => None,
            };
            let found = recommended
                .and_then(|recommended| {
                    builds
                        .iter()
                        .position(|build| Self::is_same_build(minecraft, &build.version, &recommended))
                })
                .or_else(|| {
                    let newest = lookup::newest(&builds)?.version.clone();
                    builds.iter().position(|build| build.version == newest)
                });
            return Ok(found.map(|index| builds.swap_remove(index)));
        }
        let wanted = lookup::normalise(K::NAME, minecraft, wanted);
        let key = K::build_key(minecraft, &wanted);
        let found = builds
            .iter()
            .position(|build| build.version == *wanted)
            .or_else(|| builds.iter().position(|build| K::build_key(minecraft, &build.version) == key))
            // A pack may leave out the tag of a build that is not a release. Only a build no release shares its number with
            // is found this way, since the two lookups above come first.
            .or_else(|| {
                builds
                    .iter()
                    .position(|build| lookup::untagged(K::build_key(minecraft, &build.version)) == key)
            });
        Ok(found.map(|index| builds.swap_remove(index)))
    }

    /// The newest build the loader lists for `minecraft`: its newest release, or its newest build of any kind when it has no
    /// release. `None` when it lists nothing for that version.
    pub async fn newest_build(&self, minecraft: &str) -> Result<Option<LoaderVersion>, LoaderError> {
        let builds = self.versions_for_minecraft(minecraft).await?;
        Ok(lookup::newest(&builds).cloned())
    }

    /// Whether two names mean the same build for `minecraft`, however each writes the Minecraft version around it.
    pub fn is_same_build(minecraft: &str, a: &str, b: &str) -> bool {
        K::build_key(minecraft, a) == K::build_key(minecraft, b)
    }

    /// Downloads the loader version's client-side libraries into `into` and returns
    /// their paths. Progress events flow through `progress` when given.
    ///
    /// Versions obtained from [`Loader::list_versions`] carry no Minecraft binding for
    /// most kinds; fetch them with [`Loader::versions_for_minecraft`] first or this
    /// fails with [`LoaderError::MinecraftVersionUnknown`].
    pub async fn download_client(
        &self,
        version: &LoaderVersion,
        into: impl AsRef<Path>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<Vec<PathBuf>, LoaderError> {
        K::download_client(&self.http, version, into.as_ref(), progress).await
    }

    /// Installs `version` into `game_dir`, which becomes a `.minecraft`-style folder:
    /// the version JSON lands under `versions/<id>/`, libraries under `libraries/`, and
    /// Forge and NeoForge run their installer with `java`. Installer output lines go to
    /// `lines` when given; the installer is stopped if that receiver is dropped.
    ///
    /// Fabric and Quilt need a version bound to a Minecraft version, as
    /// [`Loader::download_client`] does. Vanilla fails with
    /// [`LoaderError::InstallUnsupported`].
    pub async fn install(
        &self,
        version: &LoaderVersion,
        game_dir: impl AsRef<Path>,
        java: impl AsRef<Path>,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<InstalledVersion, LoaderError> {
        K::install(&self.http, version, game_dir.as_ref(), java.as_ref(), lines, progress).await
    }

    /// Installs as [`Loader::install`] does, but does not check the files the installer's processors build against the
    /// hashes the installer lists. Those hashes depend on the zlib of the Java that runs it, so an install that failed with
    /// [`LoaderError::is_output_mismatch`] can finish this way. Every downloaded file is still checked.
    pub async fn install_unchecked(
        &self,
        version: &LoaderVersion,
        game_dir: impl AsRef<Path>,
        java: impl AsRef<Path>,
        lines: Option<&Sender<String>>,
        progress: Option<&Sender<DownloadProgress>>,
    ) -> Result<InstalledVersion, LoaderError> {
        K::install_unchecked(&self.http, version, game_dir.as_ref(), java.as_ref(), lines, progress).await
    }

    /// Extracts mod metadata from a jar file.
    ///
    /// The detected format wins: [`ModInfo::loader`] reports what was actually found,
    /// never the requested kind — this marker is a convenience, not a filter.
    pub fn extract_mod_info(&self, jar: impl AsRef<Path>) -> Result<ModInfo, LoaderError> {
        if !K::SUPPORTS_MOD_INFO {
            return Err(LoaderError::ModInfoUnsupported { loader: K::NAME });
        }
        K::extract_mod_info(jar.as_ref())
    }
}

/// The picture a mod jar declares as its icon, as the bytes of the file. `None` when the jar declares none,
/// or the file it names is missing, too large, or unreadable.
///
/// Each loader names its icon in its own metadata, and this reads it from there, so the icon is found even
/// when the jar's metadata does not parse. Any loader's jar works, so no loader marker is needed.
pub fn mod_icon(jar: impl AsRef<Path>) -> Option<Vec<u8>> {
    mod_info::icon::read(jar.as_ref())
}
