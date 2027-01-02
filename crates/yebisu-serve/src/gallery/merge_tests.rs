use serde_json::{Value, json};

use super::*;

type Test = Result<(), Box<dyn std::error::Error>>;

fn of_json(seen: &Value, made: &Value, now: &Value) -> Result<Option<Value>, String> {
    let merged = merged(&seen.to_string(), &made.to_string(), &now.to_string())?;
    let text = merged.as_deref().map(serde_json::from_str);
    text.transpose().map_err(|error| error.to_string())
}

/// What came into the settings since the script got its copy stays.
#[test]
fn settings_get_only_what_the_script_changed() -> Test {
    let hook = |name: &str| json!({"hooks": [{"type": "command", "command": name}]});
    let seen = json!({"model": "x", "old": 1, "hooks": {"Stop": [hook("mine")]}});
    let made = json!({"model": "y", "hooks": {"Stop": [hook("mine"), hook("its")]}});
    let now = json!({
        "model": "x", "old": 1, "theme": "light",
        "hooks": {"Stop": [hook("mine"), hook("ours")], "Start": [hook("new")]},
    });
    let new = json!({
        "model": "y", "theme": "light",
        "hooks": {"Stop": [hook("mine"), hook("ours"), hook("its")], "Start": [hook("new")]},
    });
    assert_eq!(of_json(&seen, &made, &now)?, Some(new.clone()));
    // Once is enough.
    assert_eq!(of_json(&seen, &made, &new)?, None);
    Ok(())
}

/// The script saw the hook of another entry, and that has gone since with everything around
/// it. What the script brought comes alone, and a status line comes whole.
#[test]
fn what_went_since_does_not_come_back() -> Test {
    let hook = |name: &str| json!({"hooks": [{"type": "command", "command": name}]});
    let line = |command: &str| json!({"type": "command", "command": command});
    let seen = json!({
        "model": "x", "statusLine": line("theirs"), "list": {"a": ["theirs"]},
        "hooks": {"Stop": [hook("theirs")], "Start": [hook("theirs")]},
    });
    let made = json!({
        "model": "x", "statusLine": line("its"), "list": {"a": []},
        "hooks": {"Stop": [hook("theirs"), hook("its")], "Start": [hook("theirs")]},
        "new": {"empty": {}},
    });
    let new = json!({
        "mine": 1, "statusLine": line("its"), "hooks": {"Stop": [hook("its")]},
        "new": {"empty": {}},
    });
    assert_eq!(
        of_json(&seen, &made, &json!({"mine": 1}))?,
        Some(new.clone())
    );
    assert_eq!(of_json(&seen, &made, &new)?, None);
    Ok(())
}

#[test]
fn lines_are_added_to_what_is_there_now() -> Test {
    assert_eq!(merged("a\n", "a\nb\n", "a\n")?, Some("a\nb\n".to_owned()));
    assert_eq!(
        merged("a\n", "a\nb\n", "a\nc")?,
        Some("a\nc\nb\n".to_owned())
    );
    assert_eq!(merged("a\n", "b\na\n", "c\n")?, Some("b\nc\n".to_owned()));
    assert_eq!(merged("a\n", "a\nb\n", "a\nb\nc\n")?, None);
    assert_eq!(merged("a\n", "a\n", "c\n")?, None);
    // Changed in the middle on both sides: only as a whole.
    assert_eq!(
        merged("a\nb\n", "a\nx\n", "a\nb\nc\n"),
        Err("a\nx\n".to_owned())
    );
    Ok(())
}

fn of_parted(was: &Value, made: &Value, now: &Value) -> Result<Option<Value>, String> {
    let text = parted(&was.to_string(), &made.to_string(), &now.to_string());
    let text = text.as_deref().map(serde_json::from_str);
    text.transpose().map_err(|error| error.to_string())
}

/// Only what the script changed goes, and of that only what is still as it made it.
#[test]
fn a_change_goes_alone() -> Test {
    let was = json!({"model": "x", "color": "red", "old": 1, "list": ["a"]});
    let made = json!({
        "model": "y", "color": "blue", "list": ["a", "b"], "new": {"c": 1},
    });
    let now = json!({
        "model": "y", "color": "green", "list": ["a", "b", "c"], "new": {"c": 1, "d": 2},
        "mine": true,
    });
    let without = json!({
        "model": "x", "color": "green", "old": 1, "list": ["a", "c"], "new": {"d": 2},
        "mine": true,
    });
    assert_eq!(of_parted(&was, &made, &now)?, Some(without));
    assert_eq!(of_parted(&was, &made, &made)?, Some(was));

    let text = |was, made, now| parted(was, made, now);
    assert_eq!(
        text("a\n", "a\nb\n", "a\nb\nc\n"),
        Some("a\nc\n".to_owned())
    );
    assert_eq!(text("a", "a\nb\n", "a\nb\nc\n"), Some("a\nc\n".to_owned()));
    assert_eq!(text("a\n", "a\nb\n", "a\nc\n"), Some("a\nc\n".to_owned()));
    // Somebody changed the lines that came, or the script wrote over some.
    assert_eq!(text("a\n", "a\nb\nc\n", "a\nb\nd\n"), None);
    assert_eq!(text("a\nb\n", "a\nx\n", "a\nx\nc\n"), None);
    Ok(())
}
