use super::*;

#[test]
fn a_role_round_trips_through_the_database_and_an_unknown_one_only_pulls() {
    for role in [LinkRole::Owner, LinkRole::Editor, LinkRole::Viewer] {
        assert_eq!(LinkRole::from_db(role.as_db()), role);
    }
    assert_eq!(LinkRole::from_db("admin"), LinkRole::Viewer);
    assert_eq!(LinkRole::from_api(Role::Unknown), LinkRole::Viewer);
    assert!(LinkRole::Owner.pushes() && !LinkRole::Editor.pushes());
    assert!(LinkRole::Editor.proposes() && !LinkRole::Viewer.proposes());
}

#[test]
fn standing_compares_the_last_synced_version_with_the_latest() {
    assert_eq!(standing(None, None), Standing::Empty);
    assert_eq!(standing(Some(3), None), Standing::Empty);
    assert_eq!(standing(Some(3), Some(3)), Standing::UpToDate);
    assert_eq!(standing(Some(3), Some(4)), Standing::Behind);
    assert_eq!(standing(None, Some(1)), Standing::Behind);
}

#[test]
fn a_sync_moves_the_base_and_the_time_and_keeps_the_rest() {
    let link = CloudLink::new("local".into(), 7, LinkRole::Owner, "Pack".into(), 100);
    let synced = link.synced(12, 200);
    assert_eq!(synced.base_version_id, Some(12));
    assert_eq!(synced.last_synced_at, Some(200));
    assert_eq!(synced.linked_at, 100);
    assert_eq!(synced.cloud_id, 7);
}
