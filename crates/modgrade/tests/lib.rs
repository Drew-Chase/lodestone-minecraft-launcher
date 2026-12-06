use super::*;

#[test]
fn a_lookup_groups_each_kind_of_value_in_its_own_parameter() {
    let url = lookup_url(&[
        Query::Modrinth("AANobbMI".into()),
        Query::CurseForge(394468),
        Query::Modrinth("P7dR8mSH".into()),
        Query::Sha1("a".repeat(40)),
    ]);
    assert_eq!(
        url,
        format!("{LOOKUP_URL}?modrinth=AANobbMI,P7dR8mSH&curseforge=394468&sha1={}", "a".repeat(40))
    );
}

#[test]
fn batches_hold_at_most_the_limit_and_drop_repeats() {
    let mut queries: Vec<Query> = (0..250).map(Query::CurseForge).collect();
    queries.push(Query::CurseForge(3));
    let split = batches(&queries);
    assert_eq!(split.iter().map(Vec::len).collect::<Vec<_>>(), [100, 100, 50]);
    assert!(batches(&[]).is_empty());
}
