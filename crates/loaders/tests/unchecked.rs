use std::io::{Read, Write};

use super::*;

/// An installer jar with `entries`, in a fresh folder named for the test.
fn installer(name: &str, entries: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-loaders-unchecked-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder can be made");
    let path = dir.join("forge-1.21.1-52.1.21-installer.jar");
    let mut writer = ZipWriter::new(File::create(&path).expect("the jar can be created"));
    for (name, body) in entries {
        writer.start_file(*name, SimpleFileOptions::default()).expect("an entry starts");
        writer.write_all(body.as_bytes()).expect("an entry is written");
    }
    writer.finish().expect("the jar is finished");
    path
}

fn read(jar: &Path, name: &str) -> Option<String> {
    let mut archive = ZipArchive::new(File::open(jar).expect("the copy opens")).expect("the copy is a zip");
    let mut text = String::new();
    archive.by_name(name).ok()?.read_to_string(&mut text).expect("the entry reads");
    Some(text)
}

#[tokio::test]
async fn the_copy_drops_the_output_hashes_and_the_signature_and_keeps_the_rest() {
    let jar = installer(
        "copy",
        &[
            ("META-INF/MANIFEST.MF", "Main-Class: a.B"),
            ("META-INF/FORGE.SF", "signed"),
            ("META-INF/FORGE.RSA", "block"),
            (
                PROFILE,
                r#"{"version":"v","processors":[{"jar":"a:b:1","args":["x"],"outputs":{"{P}":"{P_SHA}"}},{"jar":"c:d:1"}]}"#,
            ),
            ("maven/a/b.jar", "bytes"),
        ],
    );
    let copy = UncheckedInstaller::create("forge", &jar).await.expect("the copy is written");
    let profile: Value = serde_json::from_str(&read(copy.path(), PROFILE).expect("the profile is there")).expect("the profile is JSON");
    assert_eq!(
        profile,
        serde_json::json!({"version": "v", "processors": [{"jar": "a:b:1", "args": ["x"]}, {"jar": "c:d:1"}]})
    );
    assert_eq!(read(copy.path(), "META-INF/MANIFEST.MF").as_deref(), Some("Main-Class: a.B"));
    assert_eq!(read(copy.path(), "maven/a/b.jar").as_deref(), Some("bytes"));
    assert_eq!(read(copy.path(), "META-INF/FORGE.SF"), None);
    assert_eq!(read(copy.path(), "META-INF/FORGE.RSA"), None);

    let path = copy.path().to_path_buf();
    drop(copy);
    assert!(!path.exists(), "the copy goes once the installer has run");
    assert!(jar.exists(), "the installer itself stays");
}

#[tokio::test]
async fn an_installer_that_is_no_jar_is_reported_and_leaves_no_copy() {
    let jar = installer("broken", &[]);
    std::fs::write(&jar, b"not a zip").expect("the file can be written");
    let error = UncheckedInstaller::create("forge", &jar).await.err().expect("a broken installer fails");
    assert!(matches!(error, LoaderError::InstallerUnreadable { loader: "forge", .. }), "{error:?}");
    assert!(!jar.with_extension("unchecked.jar").exists());
}

#[test]
fn only_signature_files_count_as_a_signature() {
    assert!(is_signature("META-INF/FORGE.SF"));
    assert!(is_signature("META-INF/forge.rsa"));
    assert!(!is_signature("META-INF/MANIFEST.MF"));
    assert!(!is_signature("META-INF/maven/a.sf/pom.xml"));
    assert!(!is_signature("data/FORGE.SF"));
}
