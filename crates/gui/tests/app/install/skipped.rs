use lodestone_platforms::{SkipReason, SkippedFile};

use super::*;

fn file(name: &str, reason: SkipReason, website: Option<&str>) -> SkippedFile {
    SkippedFile {
        name: name.to_string(),
        reason,
        website: website.map(str::to_string),
    }
}

#[test]
fn a_pack_that_skips_nothing_has_no_notice() {
    assert_eq!(notice("Pack", &[]), None);
}

#[test]
fn the_notice_names_the_pack_and_each_file_with_its_reason() {
    let skipped = [
        file("Railcraft", SkipReason::ByHand, Some("https://railcraft.info")),
        file("OptiFine", SkipReason::JarMod, None),
        file("Odd", SkipReason::UnknownKind, None),
    ];
    let text = notice("Resonant Rise", &skipped).expect("a notice");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "Resonant Rise is installing without 3 files that Lodestone could not add:");
    assert_eq!(
        lines[2],
        "Railcraft: its author allows downloads only from its own page. Get it from https://railcraft.info"
    );
    assert!(lines[3].starts_with("OptiFine: it has to be patched into the game's own jar"));
    assert!(lines[4].starts_with("Odd: Lodestone does not know where this kind of file goes"));
    assert_eq!(lines.len(), 5);
}

#[test]
fn one_file_reads_in_the_singular() {
    let text = notice("Pack", &[file("A", SkipReason::ByHand, None)]).expect("a notice");
    assert!(text.starts_with("Pack is installing without 1 file that Lodestone could not add:"));
}

#[test]
fn a_long_list_names_the_first_files_and_counts_the_rest() {
    let skipped: Vec<SkippedFile> = (0..13).map(|index| file(&format!("Mod {index}"), SkipReason::ByHand, None)).collect();
    let text = notice("Pack", &skipped).expect("a notice");
    assert!(text.contains("Mod 9:") && !text.contains("Mod 10:"));
    assert!(text.ends_with("And 3 more files."));
}
