use serde_json::json;

use super::*;

fn map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(all) => all,
        _ => Map::new(),
    }
}

#[test]
fn only_what_a_script_alone_has_is_left() {
    let seen = map(json!({"global": {"a": "x.mine", "b": "app.help", "c": "app.quit"}}));
    let made = map(json!({
        "global": {
            "a": "notes.open", "b": "notes.more", "d": "notes.open",
            "e": "notes.last", "f": "other.open", "g": {"command": "tab.new", "args": {"mod": "other"}},
            "h": "mod.open:other", "i": "others.open"
        },
        "terminal": {"d": "notes.open"},
        "mod:other": {"x": "pane.close"},
        "mod:notes": {"x": "pane.close"}
    }));
    let own = [("global", "a"), ("global", "d"), ("terminal", "d")];
    let is_own = |section: &str, key: &str| own.contains(&(section, key));
    let others = ["other".to_owned()].into();
    let keys = changed(&seen, &made, &is_own, &others);
    // The person's key stays where the entry's list wants it, and one that the script took
    // away is asked for too.
    let all = json!({
        "global": {"a": "x.mine", "b": "notes.more", "e": "notes.last", "i": "others.open"},
        "mod:notes": {"x": "pane.close"}
    });
    assert_eq!(Value::from(keys.all), all);
    assert_eq!(keys.without, others);
    let none = changed(&seen, &seen, &is_own, &others);
    assert_eq!((none.all, none.without.len()), (seen, 0));
}
