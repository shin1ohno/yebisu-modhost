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
