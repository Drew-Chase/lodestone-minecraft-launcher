//! The present mode the window draws with, which Settings › Advanced picks.
//!
//! iced presents with vsync (`AutoVsync`) unless `ICED_PRESENT_MODE` names another mode, and it reads that variable once, when
//! the window opens. So a change takes effect at the next start: [`choose`] runs in `main` before any thread starts and sets
//! the variable from the saved choice. A user's own `ICED_PRESENT_MODE` wins over the setting. Automatic is iced's vsync,
//! except where vsync's queue makes the window trail the pointer and mailbox is known to work (NVIDIA under Wayland, see
//! `linux.rs`).
//!
//! iced_wgpu 0.14 hands the mode to wgpu as it is (`window/compositor.rs::configure_surface`), with no fallback, and a surface
//! that does not offer it panics there, before the window opens. FIFO and wgpu's two Auto modes work on every surface, but
//! FIFO Relaxed, Mailbox and Immediate depend on the driver. A start that draws with one of those writes a trial marker,
//! `present-mode.trial` in the config folder, and removes it once the window opens ([`window_opened`]). A marker that is still
//! there at the next start names a mode that never opened a window: that start goes back to Automatic (or to VSync, when it
//! was mailbox that failed, since Automatic may pick mailbox), saves that, and Settings says why.

#[cfg(target_os = "linux")]
mod linux;

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::app::preferences::Preferences;

/// The variable iced_wgpu reads the present mode from.
pub(crate) const ENV_VAR: &str = "ICED_PRESENT_MODE";

/// The trial marker's name in the config folder. It holds the mode's iced name.
const TRIAL_FILE: &str = "present-mode.trial";

/// How the window hands finished frames to the display. Every mode but Automatic is one iced's `ICED_PRESENT_MODE` names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentMode {
    /// Lodestone picks: VSync, or Mailbox where vsync's queue lags (NVIDIA under Wayland).
    #[default]
    Automatic,
    /// wgpu's `AutoVsync`: FIFO Relaxed where the surface offers it, otherwise FIFO. iced's own default.
    Vsync,
    /// wgpu's `AutoNoVsync`: Immediate, Mailbox or FIFO, the first the surface offers.
    NoVsync,
    /// Frames queue and show one per refresh.
    Fifo,
    /// FIFO, but a frame that misses its refresh shows at once.
    FifoRelaxed,
    /// The newest finished frame replaces the one waiting for the refresh.
    Mailbox,
    /// Each frame shows as soon as it is done.
    Immediate,
}

/// Every mode, in the order Settings lists them.
pub const PRESENT_MODES: [PresentMode; 7] = [
    PresentMode::Automatic,
    PresentMode::Vsync,
    PresentMode::NoVsync,
    PresentMode::Fifo,
    PresentMode::FifoRelaxed,
    PresentMode::Mailbox,
    PresentMode::Immediate,
];

impl PresentMode {
    /// The mode's name as `ICED_PRESENT_MODE` takes it. Automatic has none: Lodestone decides at each start.
    pub fn env_value(self) -> Option<&'static str> {
        match self {
            PresentMode::Automatic => None,
            PresentMode::Vsync => Some("vsync"),
            PresentMode::NoVsync => Some("no_vsync"),
            PresentMode::Fifo => Some("fifo"),
            PresentMode::FifoRelaxed => Some("fifo_relaxed"),
            PresentMode::Mailbox => Some("mailbox"),
            PresentMode::Immediate => Some("immediate"),
        }
    }

    /// The mode an `ICED_PRESENT_MODE` value names, read as iced reads it (any case). `None` for a value iced ignores.
    pub fn from_env_value(value: &str) -> Option<Self> {
        let value = value.trim().to_lowercase();
        PRESENT_MODES.into_iter().find(|mode| mode.env_value() == Some(value.as_str()))
    }

    /// Whether every surface can present with the mode. FIFO is required of every surface, and wgpu resolves its two Auto modes
    /// to one the surface has. The rest depend on the driver, and a start that draws with one of them is a trial.
    pub fn always_supported(self) -> bool {
        matches!(
            self,
            PresentMode::Automatic | PresentMode::Vsync | PresentMode::NoVsync | PresentMode::Fifo
        )
    }
}

/// What this start chose, which Settings shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Startup {
    /// The setting this start used: the saved one, or the mode it went back to.
    pub setting: PresentMode,
    /// The mode the window draws with: the setting itself, or the one Automatic picked (VSync or Mailbox). With an override,
    /// the mode the variable names, or VSync for a value iced ignores.
    pub drawn: PresentMode,
    /// The value of the user's own `ICED_PRESENT_MODE`, which wins over the setting.
    pub overridden: Option<String>,
    /// The mode the last start could not open its window with, when this start went back from it.
    pub fell_back: Option<PresentMode>,
    /// What Automatic picks on this system: Mailbox or VSync.
    pub automatic: PresentMode,
}

impl Startup {
    /// The value to set `ICED_PRESENT_MODE` to. `None` leaves it as it is: the user's own value, or unset for iced's vsync.
    pub fn variable(&self) -> Option<&'static str> {
        if self.overridden.is_some() {
            return None;
        }
        match self.setting {
            PresentMode::Automatic => (self.drawn == PresentMode::Mailbox).then_some("mailbox"),
            mode => mode.env_value(),
        }
    }

    /// Whether the window opening proves anything: it draws with a mode the driver may not offer.
    pub fn is_trial(&self) -> bool {
        self.overridden.is_none() && !self.drawn.always_supported()
    }
}

/// Decides this start's present mode from the saved setting, the user's `ICED_PRESENT_MODE` (`env`), the mode an unfinished
/// trial names (`failed`), and whether Automatic picks mailbox on this system.
pub fn decide(saved: PresentMode, env: Option<String>, failed: Option<PresentMode>, auto_mailbox: bool) -> Startup {
    let automatic = if auto_mailbox { PresentMode::Mailbox } else { PresentMode::Vsync };
    if let Some(value) = env {
        let drawn = PresentMode::from_env_value(&value).unwrap_or(PresentMode::Vsync);
        return Startup {
            setting: saved,
            drawn,
            overridden: Some(value),
            fell_back: None,
            automatic,
        };
    }
    let failed = failed.filter(|mode| !mode.always_supported());
    // Mailbox may be what Automatic picks, so a failed mailbox goes back to VSync. The others go back to Automatic.
    let back_to = |mode: PresentMode| {
        if mode == PresentMode::Mailbox {
            PresentMode::Vsync
        } else {
            PresentMode::Automatic
        }
    };
    let (setting, fell_back) = match failed {
        Some(mode) if mode == saved => (back_to(mode), Some(mode)),
        Some(PresentMode::Mailbox) if saved == PresentMode::Automatic => (PresentMode::Vsync, Some(PresentMode::Mailbox)),
        _ => (saved, None),
    };
    let drawn = match setting {
        PresentMode::Automatic => automatic,
        mode => mode,
    };
    Startup {
        setting,
        drawn,
        overridden: None,
        fell_back,
        automatic,
    }
}

/// This start's choice, set once by [`choose`].
static STARTUP: OnceLock<Startup> = OnceLock::new();

/// Set while a trial marker waits for the window to open.
static TRIAL_PENDING: AtomicBool = AtomicBool::new(false);

/// Chooses this start's present mode and sets `ICED_PRESENT_MODE` for iced to read. It reads the saved preferences, so the
/// roots must be chosen first (`prepare`). It writes nothing to disk: [`begin`] does, once this launcher knows it opens a window.
///
/// # Safety
///
/// It writes the process environment, so no other thread may run yet: call it in `main` before logging starts.
pub unsafe fn choose() {
    let saved = Preferences::load().settings.advanced.present_mode;
    let env = std::env::var_os(ENV_VAR).map(|value| value.to_string_lossy().into_owned());
    let failed = trial_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| PresentMode::from_env_value(&text));
    let startup = decide(saved, env, failed, auto_mailbox());
    if let Some(value) = startup.variable() {
        // SAFETY: the caller guarantees that this thread is the only one.
        unsafe { std::env::set_var(ENV_VAR, value) };
    }
    let _ = STARTUP.set(startup);
}

/// Whether Automatic picks mailbox on this system. A user's own `ICED_PRESENT_MODE` is left out: Settings shows what Automatic
/// would pick without it.
fn auto_mailbox() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::wants_mailbox(linux::Probe {
            mode_set: false,
            ..linux::probe()
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Logs the choice, saves the mode a start went back to, and writes or clears the trial marker. Call it once logging runs and
/// this launcher is the one that opens a window, so a launcher that hands over to a running one leaves no marker behind.
pub fn begin() {
    let Some(startup) = STARTUP.get() else {
        return;
    };
    match (&startup.overridden, startup.fell_back) {
        (Some(value), _) => tracing::info!("{ENV_VAR}={value} is set, so the window presents with it rather than the saved present mode"),
        (None, Some(failed)) => tracing::warn!(
            "The window did not open with the {failed:?} present mode at the last start, so it went back to {:?}",
            startup.setting
        ),
        (None, None) => tracing::info!("Presenting with {:?} (setting: {:?})", startup.drawn, startup.setting),
    }
    if startup.fell_back.is_some() {
        let setting = startup.setting;
        if let Err(error) = Preferences::update(|preferences| preferences.settings.advanced.present_mode = setting) {
            tracing::warn!("Saving the present mode that the launcher went back to failed: {error}");
        }
    }
    let Some(path) = trial_path() else {
        return;
    };
    match startup.drawn.env_value().filter(|_| startup.is_trial()) {
        Some(value) => {
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, value));
            match written {
                Ok(()) => TRIAL_PENDING.store(true, Ordering::Relaxed),
                Err(error) => tracing::warn!("Could not write the present mode trial marker: {error}"),
            }
        }
        None => remove_trial(&path),
    }
}

/// What this start chose, once [`choose`] ran.
pub fn startup() -> Option<&'static Startup> {
    STARTUP.get()
}

/// Whether a trial marker waits for the window to open.
pub fn trial_pending() -> bool {
    TRIAL_PENDING.load(Ordering::Relaxed)
}

/// The window opened, so the trial's mode works on this system: the marker goes. It touches the disk, so it runs on the
/// blocking pool.
pub fn window_opened() {
    if TRIAL_PENDING.swap(false, Ordering::Relaxed)
        && let Some(path) = trial_path()
    {
        remove_trial(&path);
    }
}

/// Removes the trial marker. A marker that is not there is fine.
fn remove_trial(path: &std::path::Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!("Could not remove the present mode trial marker: {error}"),
    }
}

/// `<config dir>/present-mode.trial`.
fn trial_path() -> Option<PathBuf> {
    crate::app::paths::config_dir().map(|dir| dir.join(TRIAL_FILE))
}

#[cfg(test)]
#[path = "../../../tests/app/present_mode/mod.rs"]
mod tests;
