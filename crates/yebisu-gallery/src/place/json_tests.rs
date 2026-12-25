use serde_json::json;

use super::*;

#[test]
fn a_line_looks_as_python_writes_it() {
    let value = json!({"b": [1, 2.5, null, true], "a": {"é\"": "😀\n"}, "c": []});
    let expected = r#"{"b": [1, 2.5, null, true], "a": {"\u00e9\"": "\ud83d\ude00\n"}, "c": []}"#;
    assert_eq!(line(&value), expected);
}

#[test]
fn a_value_is_read_out_of_running_text() {
    let text = r#"so {"a": [1]} and"#;
    assert_eq!(read_at(text, 3), Some((json!({"a": [1]}), 13)));
    assert_eq!(read_at(text, 0), None);
    assert_eq!(read_at("{\"a\": 1", 0), None);
}

#[test]
fn numbers_stay_within_bounds() {
    let value = json!({"a": 700, "b": "700", "c": true});
    assert_eq!(number(value.get("a"), 24.0, 480.0), Some(480.0));
    assert_eq!(number(value.get("b"), 24.0, 480.0), None);
    assert_eq!(number(value.get("c"), 24.0, 480.0), None);
}
