use super::*;

fn api_error(code: &str, paths: Vec<String>, game: bool) -> Error {
    Error::Api {
        status: 409,
        code: ErrorCode::from_code(code),
        retry_after: None,
        missing: Vec::new(),
        paths,
        game,
    }
}

#[test]
fn a_merge_conflict_carries_its_paths_and_the_game() {
    let failure = merge_failure(&api_error("merge_conflict", vec!["mods/a.jar".into()], true));
    assert_eq!(
        failure,
        MergeFailure::Conflict {
            paths: vec!["mods/a.jar".into()],
            game: true
        }
    );
}

#[test]
fn any_other_merge_error_is_a_failure() {
    assert_eq!(
        merge_failure(&api_error("stale_base", Vec::new(), false)),
        MergeFailure::Failed(Failure::Api(ErrorCode::StaleBase))
    );
}
