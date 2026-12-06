use super::*;

const BODY: &str = r#"{
  "version": 1,
  "generated_at": "2026-12-06T10:00:00Z",
  "data_updated_at": "2026-12-06T08:00:00Z",
  "notice": null,
  "terms": "t",
  "docs": "d",
  "results": [
    {"query":"modrinth:AANobbMI","found":true,"project":{"id":"mg_1","slug":"sodium","type":"mod","title":"Sodium",
      "url":"https://modgrade.com/minecraft/mods/sodium","grade":null,"grade_note":null,"security":"passed",
      "malware_platforms":null,"malware_confirmed":null,"malware_scope":null,
      "coverage":{"latest_files":4,"checked":4,"code_read":4,"read_in_part":0,"cannot_check":0,"recent_versions_only":false},
      "modrinth_id":"AANobbMI","curseforge_id":394468,"reasons":null,"checked_at":"2026-12-01T00:00:00Z","game":"minecraft"},
     "malware_on_this_platform":false,"file":null},
    {"query":"sha1:0123456789abcdef0123456789abcdef01234567","found":true,"project":{"url":"https://modgrade.com/minecraft/mods/bad",
      "security":"malware","malware_platforms":["curseforge"],"malware_confirmed":true,"malware_scope":"some_files",
      "reasons":["steals_logins","a_new_code"],"coverage":null},
     "malware_on_this_platform":null,"file":{"sha1":"0123456789abcdef0123456789abcdef01234567","result":"malware"}},
    {"query":"curseforge:1","found":false,"project":null,"malware_on_this_platform":null,"file":null},
    {"query":"modrinth:XYZ","found":true,"project":{"url":"u","security":"something_new"}}
  ]
}"#;

#[test]
fn answers_read_with_every_documented_field() {
    let answers = parse(BODY).expect("the body reads");
    assert_eq!(answers.len(), 4);
    let sodium = &answers[0];
    let project = sodium.project.as_ref().expect("a project");
    assert_eq!(project.security, Security::Passed);
    assert_eq!(project.url, "https://modgrade.com/minecraft/mods/sodium");
    assert_eq!(project.coverage.as_ref().map(|coverage| coverage.checked), Some(4));
    assert!(project.reasons.is_empty() && project.malware_platforms.is_empty());
    assert_eq!(sodium.security(), Some(&Security::Passed));
    assert!(!sodium.confirmed_malware());
}

#[test]
fn a_files_own_result_comes_before_its_projects() {
    let answers = parse(BODY).expect("the body reads");
    let bad = &answers[1];
    assert_eq!(bad.security(), Some(&Security::Malware));
    assert!(bad.confirmed_malware());
    assert_eq!(bad.project.as_ref().expect("a project").reasons, ["steals_logins", "a_new_code"]);
}

#[test]
fn an_unknown_project_has_no_result_and_a_new_value_is_kept() {
    let answers = parse(BODY).expect("the body reads");
    assert_eq!(answers[2].security(), None);
    assert_eq!(answers[3].security(), Some(&Security::Other("something_new".into())));
}

#[test]
fn queries_are_checked_before_they_reach_an_address() {
    assert_eq!(Query::sha1(&"AB".repeat(20)), Some(Query::Sha1("ab".repeat(20))));
    assert_eq!(Query::sha1("abc"), None);
    assert_eq!(Query::sha1(&"zz".repeat(20)), None);
    assert_eq!(Query::modrinth("AANobbMI"), Some(Query::Modrinth("AANobbMI".into())));
    assert_eq!(Query::modrinth("a&b=c"), None);
    assert_eq!(Query::CurseForge(394468).key(), "curseforge:394468");
}

#[test]
fn security_values_round_trip_and_the_retired_partial_value_reads_as_unchecked() {
    for key in ["passed", "warning", "malware", "not_checked"] {
        assert_eq!(Security::from_key(key).key(), key);
    }
    assert_eq!(Security::from_key("partly_checked"), Security::NotChecked);
}

#[test]
fn a_kept_answer_reads_back_the_same() {
    let answers = parse(BODY).expect("the body reads");
    for answer in answers {
        let text = serde_json::to_string(&answer).expect("an answer writes");
        assert_eq!(serde_json::from_str::<Answer>(&text).expect("it reads back"), answer);
    }
    assert_eq!(serde_json::to_string(&Security::NotChecked).expect("writes"), "\"not_checked\"");
}

#[test]
fn the_hash_of_an_empty_file_is_never_asked_about() {
    assert_eq!(Query::sha1(EMPTY_SHA1), None);
}
