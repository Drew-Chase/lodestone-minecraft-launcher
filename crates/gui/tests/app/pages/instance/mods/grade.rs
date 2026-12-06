use super::*;

#[test]
fn a_reason_code_this_launcher_does_not_know_reads_as_a_generic_flag() {
    assert_eq!(reason_text("steals_logins"), lang::t("modgrade.reason.steals_logins"));
    assert_eq!(reason_text("a_code_from_next_year"), lang::t("modgrade.reason.other"));
}

#[test]
fn every_result_has_its_own_label() {
    let labels: Vec<&str> = [Security::Passed, Security::Warning, Security::Malware, Security::NotChecked]
        .iter()
        .map(|security| look(security).0)
        .collect();
    let mut unique = labels.clone();
    unique.dedup();
    assert_eq!(unique.len(), 4);
    assert_eq!(look(&Security::Other("new".into())).0, look(&Security::NotChecked).0);
}
