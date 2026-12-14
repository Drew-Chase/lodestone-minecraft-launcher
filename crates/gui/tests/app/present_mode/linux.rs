//! Tests for `present_mode`. They exercise the pure choice and the path helpers, never this machine's environment.

use std::ffi::OsStr;
use std::path::PathBuf;

use super::*;

/// A system where mailbox is wanted: Wayland, the NVIDIA driver, and its Vulkan driver, with nothing set by the user.
fn nvidia_wayland() -> Probe {
    Probe {
        mode_set: false,
        backend_set: false,
        wayland: true,
        nvidia: true,
        nvidia_vulkan: true,
    }
}

#[test]
fn nvidia_on_wayland_with_vulkan_takes_mailbox() {
    assert!(wants_mailbox(nvidia_wayland()));
}

#[test]
fn a_mode_or_backend_the_user_set_is_kept() {
    assert!(
        !wants_mailbox(Probe {
            mode_set: true,
            ..nvidia_wayland()
        }),
        "ICED_PRESENT_MODE wins"
    );
    assert!(
        !wants_mailbox(Probe {
            backend_set: true,
            ..nvidia_wayland()
        }),
        "WGPU_BACKEND may pick GL"
    );
}

#[test]
fn any_missing_condition_keeps_the_default() {
    assert!(
        !wants_mailbox(Probe {
            wayland: false,
            ..nvidia_wayland()
        }),
        "X11 is not where the lag was"
    );
    assert!(
        !wants_mailbox(Probe {
            nvidia: false,
            ..nvidia_wayland()
        }),
        "other drivers keep vsync"
    );
    assert!(
        !wants_mailbox(Probe {
            nvidia_vulkan: false,
            ..nvidia_wayland()
        }),
        "GL offers no mailbox"
    );
    assert!(!wants_mailbox(Probe::default()));
}

#[test]
fn empty_variables_count_as_unset() {
    assert!(!is_set(None));
    assert!(!is_set(Some(OsStr::new(""))));
    assert!(is_set(Some(OsStr::new("wayland-0"))));
}

#[test]
fn nvidia_manifests_are_recognised_by_name() {
    assert!(is_nvidia_icd(OsStr::new("nvidia_icd.json")));
    assert!(is_nvidia_icd(OsStr::new("nvidia_icd.x86_64.json")));
    assert!(!is_nvidia_icd(OsStr::new("radeon_icd.x86_64.json")));
    assert!(!is_nvidia_icd(OsStr::new("intel_icd.x86_64.json")));
    assert!(!is_nvidia_icd(OsStr::new("nvidia_icd.json.bak")));
}

#[test]
fn unset_xdg_folders_take_the_defaults() {
    let folders = icd_folders(None, Some(OsStr::new("")));
    assert_eq!(
        folders,
        [
            PathBuf::from("/etc/xdg/vulkan/icd.d"),
            PathBuf::from("/etc/vulkan/icd.d"),
            PathBuf::from("/usr/local/share/vulkan/icd.d"),
            PathBuf::from("/usr/share/vulkan/icd.d"),
        ]
    );
}

#[test]
fn set_xdg_folders_replace_the_defaults() {
    let folders = icd_folders(Some(OsStr::new("/opt/data:/usr/share")), Some(OsStr::new("/opt/config")));
    assert_eq!(
        folders,
        [
            PathBuf::from("/opt/config/vulkan/icd.d"),
            PathBuf::from("/etc/vulkan/icd.d"),
            PathBuf::from("/opt/data/vulkan/icd.d"),
            PathBuf::from("/usr/share/vulkan/icd.d"),
        ]
    );
}
