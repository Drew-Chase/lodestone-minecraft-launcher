//! Moves an existing instance onto another Minecraft version and loader: the game files, its Java runtime and the loader are made
//! ready the way an install makes them, and the instance's row then names the new game. A cloud pull uses it before it lays down a
//! version made on another game (roadmap 3.10), and an in-place pack update shares [`prepare_game`].

use sipper::Sender as ProgressSender;
use sipper::{Sipper, sipper};

use super::{InstallProgress, Stage, download_stage, ensure, loader_stage, report};
use crate::app::database::Database;
use crate::app::pages::library::instance::{Instance, Loader};
use crate::app::paths::LauncherPaths;

/// The game a cloud version runs: what an instance must be on before the version's files are laid over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game {
    pub minecraft_version: String,
    pub loader: Loader,
    /// `None` for vanilla.
    pub loader_version: Option<String>,
}

impl Game {
    /// The game `instance` is on now.
    pub fn of(instance: &Instance) -> Self {
        Self {
            minecraft_version: instance.mc_version.clone(),
            loader: instance.loader,
            loader_version: match instance.loader {
                Loader::Vanilla => None,
                _ => instance.loader_version.clone(),
            },
        }
    }

    /// True when `instance` already runs this game, so nothing needs installing.
    pub fn matches(&self, instance: &Instance) -> bool {
        *self == Self::of(instance)
    }
}

/// The version id an instance launches and the Java runtime it runs on, once the game files are ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub version_id: String,
    pub java_name: String,
}

/// Makes `game`'s files ready in the shared store: the Minecraft version, its Java runtime, and the loader. The locks are taken in
/// the order every install takes them.
pub(crate) async fn prepare_game(
    paths: &LauncherPaths,
    client: &reqwest::Client,
    game: &Game,
    progress: &mut ProgressSender<InstallProgress>,
) -> Result<Prepared, String> {
    let mc = game.minecraft_version.as_str();
    report(progress, Stage::Resolve, None, format!("Minecraft {mc}")).await;
    let vanilla = {
        let _version = ensure::lock(format!("version:{mc}")).await;
        ensure::vanilla(paths, client, mc).await?
    };
    let component = vanilla
        .java_version
        .as_ref()
        .map_or_else(|| "jre-legacy".to_string(), |java| java.component.clone());
    let downloaded = download_stage(progress, paths, client, &vanilla, &component).await?;
    let (java_binary, java_name) = downloaded.java;
    let version_id = match game.loader {
        Loader::Vanilla => mc.to_string(),
        loader => {
            loader_stage(
                progress,
                paths,
                mc,
                loader,
                game.loader_version.as_deref(),
                &java_binary,
                vanilla.java_major(),
            )
            .await?
        }
    };
    Ok(Prepared {
        version_id,
        java_name: java_name.to_string(),
    })
}

/// Moves `instance` onto `game` and saves its row, resolving to the instance as it now stands. Its files are not touched: the
/// caller lays down whatever the new game needs.
pub fn switch_game(paths: LauncherPaths, db: Database, instance: Instance, game: Game) -> impl Sipper<Result<Instance, String>, InstallProgress> {
    sipper(move |mut progress: ProgressSender<InstallProgress>| async move {
        let client = lodestone_net::client();
        let prepared = prepare_game(&paths, &client, &game, &mut progress).await?;
        let switched = switched(instance, &game, &prepared);
        db.set_game(&switched).await?;
        report(&mut progress, Stage::Finish, None, switched.name.clone()).await;
        Ok(switched)
    })
}

/// `instance` as it stands on `game`, launched through `prepared`.
pub fn switched(mut instance: Instance, game: &Game, prepared: &Prepared) -> Instance {
    instance.mc_version = game.minecraft_version.clone();
    instance.loader = game.loader;
    instance.loader_version = game.loader_version.clone();
    instance.version_id = Some(prepared.version_id.clone());
    instance.java_component = Some(prepared.java_name.clone());
    instance
}

#[cfg(test)]
#[path = "../../../tests/app/install/game.rs"]
mod tests;
