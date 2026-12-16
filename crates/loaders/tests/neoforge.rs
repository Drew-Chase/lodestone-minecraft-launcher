use super::*;
use serde_json::json;

#[test]
fn a_build_names_the_minecraft_version_it_is_for() {
    for (build, minecraft) in [
        ("20.2.93", "1.20.2"),
        ("21.0.167", "1.21"),
        ("21.1.95", "1.21.1"),
        ("21.10.64", "1.21.10"),
        ("21.0.40-beta", "1.21"),
        ("26.1.0.19-beta", "26.1"),
        ("26.1.1.15-beta", "26.1.1"),
        ("26.1.2.130", "26.1.2"),
        ("26.4.0.16-beta", "26.4"),
        ("26.1.0.0-alpha.1+snapshot-1", "26.1-snapshot-1"),
        ("26.1.0.0-alpha.15+pre-3", "26.1-pre-3"),
        ("0.25w14craftmine.5-beta", "25w14craftmine"),
    ] {
        assert_eq!(minecraft_of(build).as_deref(), Some(minecraft), "{build}");
    }
    assert_eq!(minecraft_of("nonsense"), None);
}

#[test]
fn the_first_neoforge_is_listed_by_its_own_number() {
    let build = legacy_build("1.20.1-47.1.106").expect("a build of the first NeoForge");
    assert_eq!((build.version.as_str(), build.minecraft.as_deref()), ("47.1.106", Some("1.20.1")));
    assert_eq!(legacy_build("47.1.82"), None, "the one version with no installer is left out");

    let [(installer_url, installer_path), _] = artifact_urls("47.1.106", "1.20.1");
    assert_eq!(
        installer_url,
        "https://maven.neoforged.net/releases/net/neoforged/forge/1.20.1-47.1.106/forge-1.20.1-47.1.106-installer.jar"
    );
    assert_eq!(installer_path, PathBuf::from("neoforge-1.20.1-47.1.106-installer.jar"));
}

#[test]
fn a_build_is_the_same_with_its_minecraft_version_in_front() {
    use crate::Loader;
    assert!(Loader::<NeoForge>::is_same_build("1.20.1", "47.1.106", "1.20.1-47.1.106"));
    assert!(!Loader::<NeoForge>::is_same_build("1.20.1", "47.1.106", "47.1.105"));
    assert!(!Loader::<NeoForge>::is_same_build("26.4", "26.4.0.16-beta", "26.4.0.16"));
}

#[test]
fn pre_release_suffixes_are_unstable() {
    assert!(is_stable("21.1.95"));
    assert!(is_stable("26.3.0.94"));
    assert!(!is_stable("0.25w14craftmine.3-beta"));
    assert!(!is_stable("21.0.40-beta"));
    assert!(!is_stable("21.0.1-prerelease"));
}

#[test]
fn the_versions_envelope_parses() {
    // Recorded shape from the NeoForged maven API (first and last entries).
    let payload = json!({ "isSnapshot": false, "versions": ["0.25w14craftmine.3-beta", "20.4.237", "21.1.95", "26.3.0.94"] });
    let versions: NeoForgeVersions = serde_json::from_value(payload).expect("envelope parses");
    assert_eq!(versions.versions.len(), 4);
    assert_eq!(versions.versions[0], "0.25w14craftmine.3-beta");
    assert_eq!(versions.versions[3], "26.3.0.94");
}

#[test]
fn artifact_urls_cover_installer_and_universal() {
    let [(installer_url, installer_path), (universal_url, universal_path)] = artifact_urls("21.1.95", "1.21.1");
    assert_eq!(
        installer_url,
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.1.95/neoforge-21.1.95-installer.jar"
    );
    assert_eq!(installer_path, PathBuf::from("neoforge-21.1.95-installer.jar"));
    assert_eq!(
        universal_url,
        "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.1.95/neoforge-21.1.95-universal.jar"
    );
    assert_eq!(universal_path, PathBuf::from("neoforge-21.1.95-universal.jar"));
}
