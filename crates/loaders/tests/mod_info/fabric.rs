use super::*;

#[test]
fn raw_line_breaks_inside_strings_are_read() {
    let document = parse_lenient("{\n  \"id\": \"a\",\n  \"description\": \"one\ntwo\tthree \\\"quoted\\\" \\\\\"\n}").expect("parses");
    assert_eq!(document["id"], "a");
    assert_eq!(document["description"], "one\ntwo\tthree \"quoted\" \\");
}

#[test]
fn text_that_is_not_json_is_still_refused() {
    assert_eq!(parse_lenient("{ \"id\": "), None);
}
