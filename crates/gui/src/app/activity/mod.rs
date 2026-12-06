//! Mod activity: what each mod touches while the game runs.
//!
//! With Monitor mod activity on, a launch runs the game with the activity agent (`agent/`, a Java agent embedded in the
//! launcher at build time). The agent hooks the JDK's file, network, process and native-library calls, works out from the
//! stack which mods made each one, and appends the totals to a log in [`runs_dir`]. When the run ends, the launcher reads
//! that log into the database ([`ingest`]) and removes it. The Mods tab's access log shows a mod's rows, each scored by
//! [`risk`].

pub mod event;
pub mod ingest;
pub mod resolve;
pub mod risk;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha1::{Digest, Sha1};

use crate::app::paths::{self, LauncherPaths};

include!(concat!(env!("OUT_DIR"), "/agent.rs"));

/// How often the agent writes what it has counted, in milliseconds. A game that is killed loses at most this much.
const FLUSH_MILLIS: u32 = 2000;

/// Whether this build carries the agent. A build made without `just agent` first does not, and the setting says so.
pub fn available() -> bool {
    AGENT_JAR.is_some()
}

/// The folder the logs of `instance`'s monitored runs wait in until they are read: `activity/<instance>/` in the config
/// folder, which Clear cache leaves alone, since a running game is still writing there.
pub fn runs_dir(instance: &str) -> Option<PathBuf> {
    Some(paths::config_dir()?.join("activity").join(instance))
}

/// The folder every instance's run logs wait in.
pub fn all_runs_dir() -> Option<PathBuf> {
    Some(paths::config_dir()?.join("activity"))
}

/// What a monitored launch needs: the JVM argument that starts the agent, and the log it will write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFiles {
    pub argument: String,
    pub log: PathBuf,
}

/// Puts the agent on disk, once per version of it, and writes the settings of the run that starts at `started_ms` for
/// `instance`, whose folder is `directory`. Reads and writes files, so it runs on the blocking pool.
pub fn prepare_run(paths: &LauncherPaths, instance: &str, directory: &Path, started_ms: i64) -> Result<RunFiles, String> {
    let bytes = AGENT_JAR.ok_or("this build has no activity agent")?;
    let jar = paths.meta().join("agents").join(format!("lodestone-agent-{}.jar", short_hash(bytes)));
    if !jar.is_file() {
        std::fs::create_dir_all(jar.parent().unwrap_or(Path::new("."))).map_err(|error| error.to_string())?;
        lodestone_fs::write_atomic(&jar, bytes).map_err(|error| error.to_string())?;
    }
    let folder = runs_dir(instance).ok_or("the config folder is unknown")?;
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let log = folder.join(format!("{started_ms}.jsonl"));
    let config = folder.join(format!("{started_ms}.properties"));
    let roots = [directory.join("mods"), directory.join(".fabric").join("processedMods")];
    lodestone_fs::write_atomic(&config, properties(&log, &roots).as_bytes()).map_err(|error| error.to_string())?;
    Ok(RunFiles {
        argument: format!("-javaagent:{}={}", jar.display(), config.display()),
        log,
    })
}

/// The agent's settings file. Paths go in with forward slashes, which Java reads on every system, since a backslash is an
/// escape in a properties file.
pub fn properties(log: &Path, roots: &[PathBuf]) -> String {
    let mut text = format!("output={}\nflush={FLUSH_MILLIS}\n", property_path(log));
    for (index, root) in roots.iter().enumerate() {
        let _ = writeln!(text, "root.{index}={}", property_path(root));
    }
    text
}

fn property_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// The first twelve hex digits of the SHA-1 of `bytes`, which name the agent's jar on disk so a new launcher never writes
/// over a jar a running game still holds.
fn short_hash(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    digest.iter().take(6).fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The settings file that sits beside a run's log.
pub fn config_of(log: &Path) -> PathBuf {
    log.with_extension("properties")
}

/// Every run log waiting in [`all_runs_dir`], with the instance it belongs to. Reads folders, so it runs on the blocking pool.
pub fn waiting_logs() -> Vec<(String, PathBuf)> {
    let Some(root) = all_runs_dir() else {
        return Vec::new();
    };
    let Ok(instances) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut logs = Vec::new();
    for instance in instances.flatten() {
        let Some(id) = instance.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(files) = std::fs::read_dir(instance.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|extension| extension == "jsonl") {
                logs.push((id.clone(), path));
            }
        }
    }
    logs
}

/// Removes a read run's log and its settings file. A file already gone is fine.
pub fn remove_run(log: &Path) {
    let _ = std::fs::remove_file(log);
    let _ = std::fs::remove_file(config_of(log));
}

#[cfg(test)]
#[path = "../../../tests/app/activity/mod.rs"]
mod tests;
