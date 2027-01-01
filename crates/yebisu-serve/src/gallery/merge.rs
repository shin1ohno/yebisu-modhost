//! A script changed its copy of a file of the person. Meanwhile the file itself may have
//! changed too: the same change is made to what is there now, and nothing else.

use serde_json::{Map, Value};

use super::journal::written;

/// What the file would be: `seen` is what the script got, `made` what it made of that,
/// `now` what is there. Nothing if the change is in it already; an error if it can only
/// be replaced as a whole, which then has to be seen and approved as that.
pub fn merged(seen: &str, made: &str, now: &str) -> Result<Option<String>, String> {
    if now == made || seen == made {
        return Ok(None);
    }
    if now == seen {
        return Ok(Some(made.to_owned()));
    }
    let whole = || made.to_owned();
    let values = [seen, made, now].map(serde_json::from_str::<Map<String, Value>>);
    if let [Ok(seen), Ok(changed), Ok(old)] = values {
        let new = objects(&seen, &changed, &old);
        return match new == old {
            true => Ok(None),
            false => written(&new, now).map(Some).map_err(|_| whole()),
        };
    }
    // Lines at the end or at the beginning, as scripts add them.
    if let Some(added) = made.strip_prefix(seen) {
        let gap = if now.is_empty() || now.ends_with('\n') || added.starts_with('\n') {
            ""
        } else {
            "\n"
        };
        let is_there = now.contains(added.trim());
        return Ok((!is_there).then(|| format!("{now}{gap}{added}")));
    }
    if let Some(added) = made.strip_suffix(seen) {
        let is_there = now.contains(added.trim());
        return Ok((!is_there).then(|| format!("{added}{now}")));
    }
    Err(whole())
}

fn objects(
    seen: &Map<String, Value>,
    made: &Map<String, Value>,
    now: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = now.clone();
    for (key, new) in made {
        let before = seen.get(key);
        if before != Some(new) {
            let now = now.get(key);
            out.insert(key.clone(), values(before, new, now));
        }
    }
    for (key, before) in seen {
        if !made.contains_key(key) && now.get(key) == Some(before) {
            out.shift_remove(key);
        }
    }
    out
}

fn values(seen: Option<&Value>, made: &Value, now: Option<&Value>) -> Value {
    match (made, now) {
        (Value::Object(made), Some(Value::Object(now))) => {
            let none = Map::new();
            let seen = seen.and_then(Value::as_object).unwrap_or(&none);
            Value::Object(objects(seen, made, now))
        }
        (Value::Array(made), Some(Value::Array(now))) => {
            let none = Vec::new();
            let seen = seen.and_then(Value::as_array).unwrap_or(&none);
            let is_gone = |one: &Value| seen.contains(one) && !made.contains(one);
            let kept = now.iter().filter(|one| !is_gone(one));
            let new = made.iter();
            let new = new.filter(|one| !seen.contains(one) && !now.contains(one));
            kept.chain(new).cloned().collect()
        }
        _ => made.clone(),
    }
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
