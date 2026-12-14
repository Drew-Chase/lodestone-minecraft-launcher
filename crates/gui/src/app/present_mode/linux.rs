//! What Automatic picks on Linux: mailbox for a Wayland window drawn by NVIDIA's Vulkan driver.
//!
//! On NVIDIA's driver under Wayland the FIFO queue holds finished frames, so what the window shows trails the pointer by a
//! few frames: a row's hover highlight follows the mouse late. Mailbox replaces the queued frame with the newest one and keeps
//! vsync, and it fixes that lag. wgpu's GL backend does not offer mailbox, and a surface without it fails (see the parent
//! module), so mailbox is chosen only where it is known to work: a Wayland window, the NVIDIA driver loaded, and NVIDIA's
//! Vulkan driver installed, so wgpu picks Vulkan. A backend the user picks with `WGPU_BACKEND` may not offer it, so that
//! keeps the default too.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::ENV_VAR as PRESENT_MODE_VAR;

/// The variable wgpu reads the backends from.
const BACKEND_VAR: &str = "WGPU_BACKEND";
/// Loaded while the NVIDIA kernel driver runs, for the proprietary and the open modules alike. Nouveau does not load it.
const NVIDIA_MODULE: &str = "/sys/module/nvidia_drm";
/// The Vulkan loader's variables that replace its search for drivers with a list of files.
const ICD_LIST_VARS: [&str; 2] = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"];

/// What the choice depends on, read from the environment and the system by [`probe`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Probe {
    /// `ICED_PRESENT_MODE` is set, so the user chose the mode.
    pub mode_set: bool,
    /// `WGPU_BACKEND` is set, so the user chose the backend, which may not offer mailbox.
    pub backend_set: bool,
    /// winit opens a Wayland window: `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` is set and not empty.
    pub wayland: bool,
    /// The NVIDIA kernel driver is loaded.
    pub nvidia: bool,
    /// NVIDIA's Vulkan driver is installed, so wgpu draws through Vulkan rather than GL.
    pub nvidia_vulkan: bool,
}

/// Whether the window should present with mailbox, given `probe`.
pub fn wants_mailbox(probe: Probe) -> bool {
    !probe.mode_set && !probe.backend_set && probe.wayland && probe.nvidia && probe.nvidia_vulkan
}

/// Reads what [`wants_mailbox`] needs.
pub fn probe() -> Probe {
    Probe {
        mode_set: std::env::var_os(PRESENT_MODE_VAR).is_some(),
        backend_set: std::env::var_os(BACKEND_VAR).is_some(),
        wayland: ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .into_iter()
            .any(|name| is_set(std::env::var_os(name).as_deref())),
        nvidia: Path::new(NVIDIA_MODULE).exists(),
        nvidia_vulkan: nvidia_vulkan_installed(),
    }
}

/// Whether a variable's value counts as set: present and not empty, as winit reads the Wayland variables.
pub fn is_set(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

/// Whether NVIDIA's Vulkan driver is one the Vulkan loader will find. A list in `VK_DRIVER_FILES` or `VK_ICD_FILENAMES`
/// replaces the loader's search, so it decides alone. Otherwise the loader's folders are searched.
fn nvidia_vulkan_installed() -> bool {
    for name in ICD_LIST_VARS {
        if let Some(list) = std::env::var_os(name).filter(|list| !list.is_empty()) {
            return std::env::split_paths(&list).any(|file| file.file_name().is_some_and(is_nvidia_icd));
        }
    }
    let data = std::env::var_os("XDG_DATA_DIRS");
    let config = std::env::var_os("XDG_CONFIG_DIRS");
    icd_folders(data.as_deref(), config.as_deref())
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .any(|entry| is_nvidia_icd(&entry.file_name()))
}

/// The folders the Vulkan loader looks for driver manifests in, from `XDG_DATA_DIRS` and `XDG_CONFIG_DIRS` (empty or
/// unset takes the XDG defaults) and `/etc`.
pub fn icd_folders(data_dirs: Option<&OsStr>, config_dirs: Option<&OsStr>) -> Vec<PathBuf> {
    let listed = |value: Option<&OsStr>, default: &str| -> Vec<PathBuf> {
        match value.filter(|value| !value.is_empty()) {
            Some(value) => std::env::split_paths(value).collect(),
            None => std::env::split_paths(default).collect(),
        }
    };
    let mut folders: Vec<PathBuf> = listed(config_dirs, "/etc/xdg")
        .into_iter()
        .chain([PathBuf::from("/etc")])
        .chain(listed(data_dirs, "/usr/local/share:/usr/share"))
        .map(|root| root.join("vulkan").join("icd.d"))
        .collect();
    folders.dedup();
    folders
}

/// Whether a driver manifest's file name is NVIDIA's: `nvidia_icd.json`, or a variant such as `nvidia_icd.x86_64.json`.
pub fn is_nvidia_icd(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| name.starts_with("nvidia") && name.ends_with(".json"))
}

#[cfg(test)]
#[path = "../../../tests/app/present_mode/linux.rs"]
mod tests;
