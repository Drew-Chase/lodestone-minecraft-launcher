use chrono::Timelike;
use std::fmt::Write as _;
use std::path::Path;
use walkdir::WalkDir;

fn main() {
    for entry in WalkDir::new("src") {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            println!("cargo:rerun-if-changed={}", entry.path().display());
        }
    }
    generate_build_number();
    generate_icon();
    generate_languages();
    generate_agent();
}

fn generate_build_number() {
    let seconds_past_in_day = chrono::Local::now().num_seconds_from_midnight();
    let build = chrono::Local::now().format("%Y%m%d").to_string();
    let build = format!("{}.{:06}", build, seconds_past_in_day);
    println!("cargo:rustc-env=BUILD={build}");
}

fn generate_icon() {
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("../../res/icon/icon.ico");
        res.set("ProductName", "Lodestone Minecraft Launcher");
        res.compile().expect("Failed to compile resource");
    }
}

/// Embeds every catalogue under `res/lang`. Writes `languages.rs` into `OUT_DIR`, which
/// `app/lang/mod.rs` includes: one `(code, source)` entry per file, with `en_us` first so
/// it is the fallback.
fn generate_languages() {
    let dir = Path::new("../../res/lang");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut codes: Vec<String> = std::fs::read_dir(dir)
        .expect("reading res/lang")
        .map(|entry| entry.expect("reading res/lang").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "toml"))
        .filter_map(|path| {
            println!("cargo:rerun-if-changed={}", path.display());
            path.file_stem()?.to_str().map(str::to_owned)
        })
        .collect();
    assert!(codes.iter().any(|code| code == "en_us"), "res/lang must contain en_us.toml");
    codes.sort_by(|a, b| (a.as_str() != "en_us").cmp(&(b.as_str() != "en_us")).then_with(|| a.cmp(b)));

    let mut out = String::from("pub(crate) const LANGUAGE_FILES: &[(&str, &str)] = &[\n");
    for code in &codes {
        writeln!(
            out,
            r#"    ("{code}", include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../res/lang/{code}.toml"))),"#
        )
        .expect("formatting into a String");
    }
    out.push_str("];\n");
    let target = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("languages.rs");
    std::fs::write(target, out).expect("writing languages.rs");
}

/// Embeds the activity agent (`agent/`, built by `just agent`) when its jar exists. Writes `agent.rs` into `OUT_DIR`, which
/// `app/activity/mod.rs` includes: `AGENT_JAR` is the jar's bytes, or `None` in a build made without it, where the Monitor
/// mod activity setting shows as unavailable. `LODESTONE_AGENT_JAR` names another jar, and `LODESTONE_REQUIRE_AGENT` turns
/// a missing jar into a failed build, so a release never ships without it.
fn generate_agent() {
    println!("cargo:rerun-if-env-changed=LODESTONE_AGENT_JAR");
    println!("cargo:rerun-if-env-changed=LODESTONE_REQUIRE_AGENT");
    let jar = std::env::var_os("LODESTONE_AGENT_JAR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new("../../agent/build/libs/lodestone-agent.jar").to_path_buf());
    let found = jar.is_file();
    // A path that does not exist would rerun this script on every build, so a missing jar watches the agent's folder.
    if found {
        println!("cargo:rerun-if-changed={}", jar.display());
    } else {
        println!("cargo:rerun-if-changed=../../agent");
    }
    let required = std::env::var_os("LODESTONE_REQUIRE_AGENT").is_some_and(|value| !value.is_empty() && value != "0");
    assert!(
        found || !required,
        "LODESTONE_REQUIRE_AGENT is set but {} does not exist; run `just agent` first",
        jar.display()
    );
    let out = if found {
        let absolute = std::fs::canonicalize(&jar).expect("resolving the agent jar's path");
        format!(
            "pub(crate) const AGENT_JAR: Option<&[u8]> = Some(include_bytes!({:?}));\n",
            absolute.display().to_string()
        )
    } else {
        String::from("pub(crate) const AGENT_JAR: Option<&[u8]> = None;\n")
    };
    let target = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("agent.rs");
    std::fs::write(target, out).expect("writing agent.rs");
}
