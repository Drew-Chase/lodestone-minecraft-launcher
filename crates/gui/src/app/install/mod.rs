//! Creating an instance. The install makes sure the shared files its version needs are on disk
//! (Java, the client jar, the libraries and the assets, side by side) and then the loader. It
//! writes the instance folder and inserts the database row. Files already on disk are checked
//! rather than downloaded again. The install runs as a sipper that reports progress. Whatever it
//! created is removed again when it fails or is dropped, which is what cancelling an install in the
//! downloads queue does.

pub mod catalog;
pub(crate) mod copy;
pub(crate) mod download;
pub(crate) mod ensure;
pub mod game;
pub(crate) mod java;
pub(crate) mod loader;
pub(crate) mod migrate;
pub mod modpack;
pub(crate) mod mods;
pub(crate) mod pack;
pub(crate) mod package;
pub(crate) mod shipped;
pub(crate) mod skipped;
pub(crate) mod update;

use std::collections::HashSet;
use std::future::Future;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Local;
use sipper::Sender as ProgressSender;
use sipper::{Sipper, sipper};
use tokio::sync::mpsc;
use tracing::warn;

use crate::app::database::Database;
use crate::app::lang;
use crate::app::launch::libraries;
use crate::app::launch::manifest::Manifest;
use crate::app::launch::rules::Platform;
use crate::app::launch_settings::InstanceSettings;
use crate::app::pages::library::instance::{Biome, Instance, InstanceIcon, InstanceState, Loader};
use crate::app::paths::LauncherPaths;
use crate::app::shared_library::{AddedContent, ModSource};
use download::{PartReport, Transfer};

/// The marker a finished shared install leaves behind. Without it the install runs again.
pub(crate) const COMPLETE: &str = ".complete";

/// The marker an install leaves in its folder while it runs. A paused install keeps the folder, so
/// the resumed install knows the folder is its own.
const INSTALLING: &str = ".installing";

/// The folder the uploaded art lives in, inside the instance folder.
pub(crate) const ART_DIR: &str = ".lodestone";
const ICON_FILE: &str = "icon.png";
const BANNER_FILE: &str = "banner.png";

/// The folders every instance starts with. The instance page scans the first four.
const FOLDERS: [&str; 5] = ["mods", "saves", "screenshots", "logs", "config"];

/// Where an instance's icon comes from.
#[derive(Debug, Clone)]
pub enum IconSource {
    /// A background preset and a symbol, by catalog id.
    Composed { background: String, symbol: String },
    /// An uploaded square image, already encoded as PNG.
    Uploaded(Vec<u8>),
}

/// What the install needs, gathered from the New Instance form.
#[derive(Debug, Clone)]
pub struct InstallRequest {
    /// Where the instance folder and the shared downloads go.
    pub paths: LauncherPaths,
    /// The display name.
    pub name: String,
    /// The cleaned, unique folder name inside the instances directory.
    pub directory_name: String,
    /// The Minecraft version.
    pub mc_version: String,
    pub loader: Loader,
    /// The loader's version, for a modded instance.
    pub loader_version: Option<String>,
    /// The Mojang runtime component to use, such as `java-runtime-delta`. `None`
    /// follows the Minecraft version.
    pub java_component: Option<String>,
    pub icon: IconSource,
    /// The scene the banner shows when no banner is uploaded.
    pub biome: Biome,
    /// The scene variant for [`Self::biome`].
    pub art_seed: u64,
    /// An uploaded banner, already encoded as PNG.
    pub banner: Option<Vec<u8>>,
    /// The id the instance gets, made before the install starts so it can be shown while it runs.
    pub id: String,
    /// The page the modpack came from, when it came from an external source.
    pub source_url: Option<String>,
    /// The content platform and the project there, when the instance comes from one (see `Instance`).
    pub source_platform: Option<String>,
    pub source_project_id: Option<String>,
    /// The release of that project being installed, as the platform names it.
    pub source_version: Option<String>,
    /// The release's id on that platform, which the instance keeps so its Versions tab can tell the installed release apart.
    pub source_version_id: Option<String>,
    /// The modpack's files and overrides, when the instance is installed from a modpack.
    pub modpack: Option<modpack::Payload>,
    /// The launch overrides the instance starts with. An empty set inherits every global default.
    pub settings: InstanceSettings,
    /// Whether the instance is locked to its modpack once installed. Only a modpack installed from Discover sets it.
    pub locked: bool,
}

impl InstallRequest {
    /// The request with its instance locked to the modpack it installs. Discover's modpack installs are locked; an import is not.
    pub(crate) fn into_locked(mut self) -> Self {
        self.locked = true;
        self
    }
}

/// The stages an install goes through, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Resolve,
    Download,
    Loader,
    Modpack,
    /// A migration fetching the releases its mods move onto.
    Mods,
    /// A migration keeping a copy of the worlds and the mods, before it changes them.
    Backup,
    /// An in-place update working out what it changes, before it touches the instance.
    Plan,
    /// An in-place update writing its changes into the instance. It is not stopped part way from here on.
    Apply,
    Finish,
}

impl Stage {
    /// The line the install dialog shows while this stage runs.
    pub fn label(self) -> &'static str {
        match self {
            Stage::Resolve => lang::t("install.stage.resolve"),
            Stage::Download => lang::t("install.stage.download"),
            Stage::Loader => lang::t("install.stage.loader"),
            Stage::Modpack => lang::t("install.stage.modpack"),
            Stage::Mods => lang::t("install.stage.mods"),
            Stage::Backup => lang::t("install.stage.backup"),
            Stage::Plan => lang::t("install.stage.plan"),
            Stage::Apply => lang::t("install.stage.apply"),
            Stage::Finish => lang::t("install.stage.finish"),
        }
    }
}

/// One progress report: the stage, its fraction when known, and a detail line.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallProgress {
    pub stage: Stage,
    pub fraction: Option<f32>,
    pub detail: String,
    /// The bytes the download stage has moved, and its rate. Zero in the other stages.
    pub transfer: Transfer,
}

/// Runs the install. The sipper reports progress and resolves to the new instance, or to the reason
/// the install stopped. Dropping it removes the instance folder it made, unless `keep_folder` is set:
/// a paused install sets it, so the resumed install finds the folder again.
pub fn install(request: InstallRequest, db: Database, keep_folder: Arc<AtomicBool>) -> impl Sipper<Result<Instance, String>, InstallProgress> {
    sipper(move |mut progress: ProgressSender<InstallProgress>| async move {
        let mut folder = Folder::open(&request.paths.instance(&request.directory_name), keep_folder)?;
        let instance = run(&request, &mut progress, &folder.path, &db).await?;
        folder.keep();
        Ok(instance)
    })
}

/// The message for a folder the install could not create.
fn could_not_create(path: &Path, error: impl std::fmt::Display) -> String {
    path_failed("install.could_not_create", path, error)
}

/// The message for an install step that failed on `path`, from the catalogue key `key`.
fn path_failed(key: &'static str, path: &Path, error: impl std::fmt::Display) -> String {
    lang::t_with(
        key,
        &[("path", path.display().to_string().as_str()), ("error", error.to_string().as_str())],
    )
}

/// The instance folder an install works in. Unless it is kept, dropping it deletes the folder, so a
/// failed or cancelled install leaves nothing behind. A paused install sets `keep_on_drop` so the
/// folder stays for its resume.
struct Folder {
    path: PathBuf,
    kept: bool,
    keep_on_drop: Arc<AtomicBool>,
}

impl Folder {
    /// Opens the folder at `path`, creating it and writing the install marker. A folder that already
    /// holds the marker is taken over, which is how a resumed install picks up its paused folder.
    /// Anything else already at `path` is refused, so the install never deletes a folder it did not make.
    fn open(path: &Path, keep_on_drop: Arc<AtomicBool>) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| could_not_create(parent, error))?;
        }
        match std::fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists && path.join(INSTALLING).is_file() => {}
            Err(error) => return Err(could_not_create(path, error)),
        }
        lodestone_fs::write_atomic(&path.join(INSTALLING), b"").map_err(|error| could_not_create(path, error))?;
        Ok(Self {
            path: path.to_path_buf(),
            kept: false,
            keep_on_drop,
        })
    }

    fn keep(&mut self) {
        self.kept = true;
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if self.kept || self.keep_on_drop.load(Ordering::SeqCst) {
            return;
        }
        let path = std::mem::take(&mut self.path);
        // A loader installer that was stopped may still write for a moment, so the
        // removal waits for it to exit.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            if let Err(error) = std::fs::remove_dir_all(&path) {
                warn!("could not remove the partial instance {}: {error}", path.display());
            }
        });
    }
}

/// The stages, in order, writing the instance into `game_dir`.
async fn run(request: &InstallRequest, progress: &mut ProgressSender<InstallProgress>, game_dir: &Path, db: &Database) -> Result<Instance, String> {
    let mc = request.mc_version.as_str();
    let paths = &request.paths;
    let client = lodestone_net::client();
    report(progress, Stage::Resolve, None, format!("Minecraft {mc}")).await;
    let vanilla = {
        let _version = ensure::lock(format!("version:{mc}")).await;
        ensure::vanilla(paths, &client, mc).await?
    };

    let component = request.java_component.clone().unwrap_or_else(|| {
        vanilla
            .java_version
            .as_ref()
            .map_or_else(|| "jre-legacy".to_string(), |java| java.component.clone())
    });
    let downloaded = download_stage(progress, paths, &client, &vanilla, &component).await?;
    let (java_binary, java_name) = downloaded.java;
    let version_id = match request.loader {
        Loader::Vanilla => mc.to_string(),
        _ => {
            loader_stage(
                progress,
                &request.paths,
                &request.mc_version,
                request.loader,
                request.loader_version.as_deref(),
                &java_binary,
                vanilla.java_major(),
            )
            .await?
        }
    };
    let shipped = match &request.modpack {
        Some(payload) => modpack::stage(progress, payload, game_dir, &client).await?,
        None => Vec::new(),
    };
    finish(request, game_dir, version_id, java_name, progress, db, shipped).await
}

/// What the download stage left on disk.
pub(crate) struct Downloaded {
    /// The bundled Java program, and its short folder name.
    pub(crate) java: (PathBuf, String),
    /// The log4j config the version names, when it has one.
    pub(crate) log_config: Option<PathBuf>,
}

/// The download stage: Java, the client jar, the libraries and the assets side by side. The
/// stage reports the total of their files.
async fn download_stage(
    progress: &mut ProgressSender<InstallProgress>,
    paths: &LauncherPaths,
    client: &reqwest::Client,
    vanilla: &Manifest,
    component: &str,
) -> Result<Downloaded, String> {
    let (reports_tx, reports) = mpsc::channel::<PartReport>(256);
    let mut totals = Totals::default();
    let work = download(paths, client, vanilla, component, &reports_tx, true);
    drive(
        progress,
        reports,
        move |report| {
            let sum = totals.apply(report);
            InstallProgress {
                stage: Stage::Download,
                fraction: fraction(sum.done, sum.total),
                detail: lang::t_with(
                    "install.files_count",
                    &[("done", sum.done.to_string().as_str()), ("total", sum.total.to_string().as_str())],
                ),
                transfer: sum.transfer,
            }
        },
        work,
    )
    .await
}

/// Makes sure every shared file of the version is on disk, the parts running side by side. The
/// version's lock is held throughout, so a launch of the same version waits for it. With `verify` off the
/// libraries and assets are taken as present, so a launch does not look at them.
pub(crate) async fn download(
    paths: &LauncherPaths,
    client: &reqwest::Client,
    vanilla: &Manifest,
    component: &str,
    reports: &mpsc::Sender<PartReport>,
    verify: bool,
) -> Result<Downloaded, String> {
    let _version = ensure::lock(format!("version:{}", vanilla.id)).await;
    let plan = libraries::plan(vanilla, &paths.libraries(), Platform::current());
    let (java, log_config) = tokio::try_join!(
        java::ensure(paths, component, reports),
        version_files(paths, client, vanilla, &plan, reports, verify),
    )?;
    Ok(Downloaded { java, log_config })
}

/// A bundled Java runtime, installed under the meta folder.
pub(crate) struct BundledJava {
    /// The Java program that runs.
    pub(crate) program: PathBuf,
    /// The runtime's folder: the program and the files beside it.
    pub(crate) home: PathBuf,
}

/// The bundled Java runtime the Minecraft version `minecraft` runs on, installed under the meta folder when it is not there
/// yet. It is the runtime the game's launches use, so a later launch finds it installed. Nothing shows its download
/// progress here, so the reports are dropped as they arrive.
pub(crate) async fn bundled_java(paths: &LauncherPaths, client: &reqwest::Client, minecraft: &str) -> Result<BundledJava, String> {
    let (reports, mut received) = mpsc::channel::<PartReport>(64);
    let drain = tokio::spawn(async move { while received.recv().await.is_some() {} });
    let installed: Result<BundledJava, String> = async {
        let vanilla = {
            let _version = ensure::lock(format!("version:{minecraft}")).await;
            ensure::vanilla(paths, client, minecraft).await?
        };
        let component = vanilla
            .java_version
            .as_ref()
            .map_or_else(|| "jre-legacy".to_string(), |java| java.component.clone());
        let (program, name) = java::ensure(paths, &component, &reports).await?;
        Ok(BundledJava {
            program,
            home: paths.java(&name),
        })
    }
    .await;
    drop(reports);
    let _ = drain.await;
    installed
}

/// The version's shared files other than Java: the client jar, the libraries, the assets and the log config.
/// A launch on the system's Java needs these without a bundled runtime.
pub(crate) async fn shared_files(
    paths: &LauncherPaths,
    client: &reqwest::Client,
    vanilla: &Manifest,
    reports: &mpsc::Sender<PartReport>,
    verify: bool,
) -> Result<Option<PathBuf>, String> {
    let _version = ensure::lock(format!("version:{}", vanilla.id)).await;
    let plan = libraries::plan(vanilla, &paths.libraries(), Platform::current());
    version_files(paths, client, vanilla, &plan, reports, verify).await
}

/// Fetches Minecraft version `mc`'s client jar and JSON again. Its folder is removed first, so both come from Mojang.
/// Every instance on the version shares them, and each fetches them again at its next launch if they are gone. The
/// libraries and assets stay where they are, and the instance folders are never touched.
pub(crate) async fn reinstall_version(paths: LauncherPaths, mc: String) -> Result<(), String> {
    let client = lodestone_net::client();
    let _version = ensure::lock(format!("version:{mc}")).await;
    let folder = paths.version_dir(&mc);
    tokio::task::spawn_blocking(move || match std::fs::remove_dir_all(&folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    })
    .await
    .map_err(|error| error.to_string())??;

    let vanilla = ensure::vanilla(&paths, &client, &mc).await?;
    // The client jar reports its progress to a channel nothing reads, so the channel is drained until it closes.
    let (reports, mut drain) = mpsc::channel::<PartReport>(64);
    let drained = tokio::spawn(async move { while drain.recv().await.is_some() {} });
    let fetched = ensure::client_jar(&paths, &client, &vanilla, &reports).await;
    drop(reports);
    let _ = drained.await;
    fetched
}

/// Fetches the version's files other than Java side by side, and returns the log config's path when the version names one.
async fn version_files(
    paths: &LauncherPaths,
    client: &reqwest::Client,
    vanilla: &Manifest,
    plan: &libraries::Plan,
    reports: &mpsc::Sender<PartReport>,
    verify: bool,
) -> Result<Option<PathBuf>, String> {
    let ((), (), (), log_config) = tokio::try_join!(
        ensure::client_jar(paths, client, vanilla, reports),
        ensure::libraries(client, plan, reports, verify),
        ensure::assets(paths, client, vanilla, reports, verify),
        ensure::log_config(paths, client, vanilla),
    )?;
    Ok(log_config)
}

/// The loader stage: installs the loader into the shared store and returns the version id it
/// writes. The installer's output shows as the stage's detail lines.
pub(crate) async fn loader_stage(
    progress: &mut ProgressSender<InstallProgress>,
    paths: &LauncherPaths,
    mc: &str,
    loader: Loader,
    loader_version: Option<&str>,
    java: &Path,
    game_major: u32,
) -> Result<String, String> {
    let Some(loader_version) = loader_version else {
        return Err(lang::t("install.loader.choose_version").to_owned());
    };
    let shared = paths.meta();
    let (lines_tx, lines) = mpsc::channel::<String>(256);
    let work = loader::install(&shared, mc, loader, loader_version, java, game_major, Some(&lines_tx));
    drive(
        progress,
        lines,
        |line| InstallProgress {
            stage: Stage::Loader,
            fraction: None,
            detail: line,
            transfer: Transfer::default(),
        },
        work,
    )
    .await
}

/// Writes the folders and the uploaded art, then inserts the database row. `shipped` lists the files the modpack's
/// archives wrote, relative to the instance folder.
async fn finish(
    request: &InstallRequest,
    game_dir: &Path,
    version_id: String,
    java_name: String,
    progress: &mut ProgressSender<InstallProgress>,
    db: &Database,
    shipped: Vec<String>,
) -> Result<Instance, String> {
    report(progress, Stage::Finish, None, request.directory_name.clone()).await;
    for folder in FOLDERS {
        let path = game_dir.join(folder);
        std::fs::create_dir_all(&path).map_err(|error| could_not_create(&path, error))?;
    }

    let art_dir = game_dir.join(ART_DIR);
    let art_path = match &request.banner {
        Some(png) => {
            write_art(&art_dir, BANNER_FILE, png)?;
            Some(PathBuf::from(ART_DIR).join(BANNER_FILE))
        }
        None => None,
    };
    let icon = match &request.icon {
        IconSource::Composed { background, symbol } => InstanceIcon::Composed {
            background: background.clone(),
            symbol: symbol.clone(),
        },
        IconSource::Uploaded(png) => {
            write_art(&art_dir, ICON_FILE, png)?;
            InstanceIcon::Custom(PathBuf::from(ART_DIR).join(ICON_FILE))
        }
    };

    let instance = Instance {
        id: request.id.clone(),
        name: request.name.clone(),
        mc_version: request.mc_version.clone(),
        loader: request.loader,
        loader_version: request.loader_version.clone(),
        playtime_seconds: 0,
        mod_count: 0,
        last_played: None,
        installed_at: Local::now(),
        pinned: false,
        state: InstanceState::Idle,
        biome: request.biome,
        art_seed: request.art_seed,
        art_path,
        icon,
        directory_name: request.directory_name.clone(),
        java_component: Some(java_name),
        version_id: Some(version_id),
        source_url: request.source_url.clone(),
        source_platform: request.source_platform.clone(),
        source_project_id: request.source_project_id.clone(),
        source_version: request.source_version.clone(),
        source_version_id: request.source_version_id.clone(),
        settings: request.settings.clone(),
        locked: request.locked,
    };
    // The mods the modpack names are recorded against the new instance, in the same transaction as its row.
    let sources: Vec<ModSource> = request.modpack.as_ref().map_or_else(Vec::new, |payload| {
        payload
            .sources
            .iter()
            .map(|source| ModSource {
                instance: request.id.clone(),
                ..source.clone()
            })
            .collect()
    });
    // An install from a platform keeps the files its release shipped, and the pristine copies of its text files that an update
    // later merges against. An install from a file (Import) keeps neither, since it has no release to update from.
    let pack_files = match &request.source_platform {
        Some(_) => shipped::record(game_dir, &request.id, request.modpack.as_ref(), shipped).await?,
        None => Vec::new(),
    };
    db.insert_instance_with_files(&instance, &sources, &pack_files).await?;
    if request.source_platform.is_some()
        && let Err(error) = shipped::write_base(&request.paths.pack_base(&request.id), game_dir, &pack_files).await
    {
        // The row is in, so only the copies are lost. An update then compares against the release as far as it can tell.
        warn!("could not keep the pristine copies of {}'s files: {error}", request.name);
    }
    // The packs the modpack places are recorded as the instance's content once its row is in, so the Content tab can show
    // where they came from. A record that fails leaves the install whole, and only that pack's chip is missing.
    let packs: Vec<AddedContent> = request.modpack.as_ref().map_or_else(Vec::new, |payload| {
        payload
            .packs
            .iter()
            .map(|pack| AddedContent {
                instance: request.id.clone(),
                ..pack.clone()
            })
            .collect()
    });
    for pack in &packs {
        if let Err(error) = db.record_added(pack).await {
            warn!("could not record a pack of the modpack as the instance's content: {error}");
        }
    }
    if let Err(error) = std::fs::remove_file(game_dir.join(INSTALLING)) {
        warn!("could not remove the install marker in {}: {error}", game_dir.display());
    }
    if let IconSource::Composed { background, symbol } = &request.icon
        && let Err(error) = db.record_recent_icon(background, symbol).await
    {
        warn!("could not record the icon as recent: {error}");
    }
    Ok(instance)
}

/// Writes one piece of uploaded art into `dir`, creating `dir` first.
fn write_art(dir: &Path, file: &str, png: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|error| could_not_create(dir, error))?;
    let path = dir.join(file);
    lodestone_fs::write_atomic(&path, png).map_err(|error| path_failed("install.could_not_write", &path, error))
}

/// Reports one progress update.
async fn report(progress: &mut ProgressSender<InstallProgress>, stage: Stage, fraction: Option<f32>, detail: String) {
    progress
        .send(InstallProgress {
            stage,
            fraction,
            detail,
            transfer: Transfer::default(),
        })
        .await;
}

/// The download parts' latest counts. A stage reports their sum, so the bar moves whichever part
/// is working.
#[derive(Default)]
pub(crate) struct Totals {
    parts: [Option<PartReport>; 5],
}

/// The sum of the download parts' latest counts.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sum {
    pub(crate) done: usize,
    pub(crate) total: usize,
    pub(crate) transfer: Transfer,
}

impl Totals {
    /// Records the part's report and returns the sum of every part's latest counts.
    pub(crate) fn apply(&mut self, report: PartReport) -> Sum {
        self.parts[report.part as usize] = Some(report);
        self.parts.iter().flatten().fold(Sum::default(), |mut sum, part| {
            sum.done += part.done;
            sum.total += part.total;
            sum.transfer.done += part.transfer.done;
            sum.transfer.total += part.transfer.total;
            sum.transfer.per_second += part.transfer.per_second;
            sum
        })
    }
}

/// Runs `work` while the reports it sends on `reports` are forwarded as progress. Returns what
/// `work` returns.
pub(crate) async fn drive<P, T, R>(
    progress: &mut ProgressSender<P>,
    mut reports: mpsc::Receiver<R>,
    mut to_progress: impl FnMut(R) -> P,
    work: impl Future<Output = T>,
) -> T {
    tokio::pin!(work);
    let mut open = true;
    loop {
        tokio::select! {
            report = reports.recv(), if open => match report {
                Some(report) => progress.send(to_progress(report)).await,
                None => open = false,
            },
            output = &mut work => return output,
        }
    }
}

/// Removes the folders of installs that never finished, and returns how many went. Such a folder keeps the
/// install's marker, and no instance row names it. Only a launcher that closed mid-install leaves one, so
/// this runs at startup, before any install has started.
pub async fn sweep_partial(instances_dir: PathBuf, known: HashSet<String>) -> usize {
    tokio::task::spawn_blocking(move || {
        let Ok(entries) = std::fs::read_dir(&instances_dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if known.contains(&name) || !path.join(INSTALLING).is_file() {
                continue;
            }
            match std::fs::remove_dir_all(&path) {
                Ok(()) => removed += 1,
                Err(error) => warn!("could not remove the unfinished install {}: {error}", path.display()),
            }
        }
        removed
    })
    .await
    .unwrap_or(0)
}

/// `done` of `total` as a fraction, or `None` while the total is unknown.
pub(crate) fn fraction(done: usize, total: usize) -> Option<f32> {
    (total > 0).then(|| (done as f32 / total as f32).min(1.0))
}

/// A random identifier in the 8-4-4-4-12 shape of a uuid.
pub fn new_id() -> String {
    let hex = format!("{:032x}", fastrand::u128(..));
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

#[cfg(test)]
#[path = "../../../tests/app/install/mod.rs"]
mod tests;
