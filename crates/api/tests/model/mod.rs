use super::*;

#[test]
fn a_redacted_token_shows_its_length_only() {
    assert_eq!(format!("{:?}", Redacted("secret-token")), "<12 characters>");
}
