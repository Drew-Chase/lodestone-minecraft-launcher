//! MangoHud, the Linux overlay that draws a game's frame rate, CPU and GPU load over it. An instance that shows the overlay
//! starts its game through MangoHud's `mangohud` program. That program sets the overlay up and then starts the java program
//! it is given with `exec`, so the game keeps the process id the launch reports.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The program MangoHud installs on `PATH`.
const PROGRAM: &str = "mangohud";

/// Whether this platform has MangoHud. It is Linux's, so the setting is offered there alone.
pub const SUPPORTED: bool = cfg!(target_os = "linux");

/// The `mangohud` program on `PATH`. It is looked for on first use and kept for the rest of the run, since a view asks on
/// every redraw. So MangoHud installed while the launcher is open is found after a restart. `None` when MangoHud is not
/// installed, or when this platform has none.
pub fn program() -> Option<&'static Path> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            if !SUPPORTED {
                return None;
            }
            find_on_path(std::env::var_os("PATH").as_deref(), PROGRAM)
        })
        .as_deref()
}

/// Whether the overlay can be switched on, which needs MangoHud installed.
pub fn available() -> bool {
    program().is_some()
}

/// The program a launch runs the game through, when the instance asks for the overlay and MangoHud is installed. A launch
/// that asks for it without MangoHud starts without the overlay, and the log says so.
pub fn wrapper_for(enabled: bool) -> Option<&'static Path> {
    if !enabled || !SUPPORTED {
        return None;
    }
    let found = program();
    if found.is_none() {
        tracing::warn!("The game starts without the MangoHud overlay: `{PROGRAM}` is not on PATH.");
    }
    found
}

/// The first file called `name` in the directories `path` lists. Only absolute directories are searched, so the program a
/// launch runs does not depend on the folder the launcher was started from.
fn find_on_path(path: Option<&OsStr>, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
#[path = "../../../tests/app/launch/mangohud.rs"]
mod tests;
