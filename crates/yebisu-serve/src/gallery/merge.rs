//! A script changed its copy of a file of the person. Meanwhile the file itself may have
//! changed too: the same change is made to what is there now, and nothing else.

use serde_json::{Map, Value};

use super::journal::{parsed, written};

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
    if let [Ok(seen), Ok(changed), Ok(old)] = [seen, made, now].map(parsed) {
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

/// The file without a change that turned `was` into `made`: what came goes, as far as it
/// is still as it came. Nothing if somebody changed the same part since.
pub fn parted(was: &str, made: &str, now: &str) -> Option<String> {
    if let [Ok(was), Ok(changed), Ok(old)] = [was, made, now].map(parsed) {
        let new = objects_without(&was, &changed, &old);
        return match new == old {
            true => Some(now.to_owned()),
            false => written(&new, now).ok(),
        };
    }
    let added = made.strip_prefix(was).or_else(|| made.strip_suffix(was))?;
    let found = now.find(added).map(|at| (at, added.len()));
    let found = found.or_else(|| {
        let added = added.trim();
        now.find(added).map(|at| (at, added.len()))
    });
    let Some((at, length)) = found.filter(|_| !added.trim().is_empty()) else {
        // Somebody took it out already, or only a part of it.
        let mut lines = added.lines().map(str::trim).filter(|line| !line.is_empty());
        return (!lines.any(|line| now.contains(line))).then(|| now.to_owned());
    };
    let (above, below) = (&now[..at], &now[at + length..]);
    let is_joined = !above.is_empty() && !above.ends_with('\n') && !below.is_empty();
    let gap = if is_joined && !below.starts_with('\n') {
        "\n"
    } else {
        ""
    };
    Some(format!("{above}{gap}{below}"))
}

fn objects_without(
    was: &Map<String, Value>,
    made: &Map<String, Value>,
    now: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = now.clone();
    for (key, new) in made {
        let before = was.get(key);
        let Some(there) = now.get(key).filter(|_| before != Some(new)) else {
            continue;
        };
        match value_without(before, new, there) {
            Some(value) => drop(out.insert(key.clone(), value)),
            None => drop(out.shift_remove(key)),
        }
    }
    for (key, before) in was {
        if !made.contains_key(key) && !now.contains_key(key) {
            out.insert(key.clone(), before.clone());
        }
    }
    out
}

/// Nothing if the value goes with the change.
fn value_without(was: Option<&Value>, made: &Value, now: &Value) -> Option<Value> {
    if now == made {
        return was.cloned();
    }
    match (made, now) {
        (Value::Object(made), Value::Object(now)) => {
            let none = Map::new();
            let old = was.and_then(Value::as_object).unwrap_or(&none);
            let out = objects_without(old, made, now);
            (was.is_some() || !out.is_empty()).then(|| out.into())
        }
        (Value::Array(made), Value::Array(now)) => {
            let none = Vec::new();
            let old = was.and_then(Value::as_array).unwrap_or(&none);
            let is_ours = |one: &Value| made.contains(one) && !old.contains(one);
            let gone = old.iter().filter(|one| !made.contains(one));
            let gone = gone.filter(|one| !now.contains(one));
            let kept = now.iter().filter(|one| !is_ours(one));
            let out: Vec<Value> = kept.chain(gone).cloned().collect();
            (was.is_some() || !out.is_empty()).then(|| out.into())
        }
        // Somebody wrote another one over it.
        _ => Some(now.clone()),
    }
}

fn objects(
    seen: &Map<String, Value>,
    made: &Map<String, Value>,
    now: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = now.clone();
    for (key, new) in made {
        let before = seen.get(key);
        if before == Some(new) {
            continue;
        }
        let now = now.get(key);
        let value = values(before, new, now);
        // Where nothing is, nothing comes of a change that only took something away.
        if now.is_some() || !is_hollow(&value) || before.is_none() {
            out.insert(key.clone(), value);
        }
    }
    for (key, before) in seen {
        if !made.contains_key(key) && now.get(key) == Some(before) {
            out.shift_remove(key);
        }
    }
    out
}

fn is_hollow(value: &Value) -> bool {
    match value {
        Value::Object(all) => all.is_empty(),
        Value::Array(all) => all.is_empty(),
        _ => false,
    }
}

fn values(seen: Option<&Value>, made: &Value, now: Option<&Value>) -> Value {
    match (made, now) {
        (Value::Object(made), Some(Value::Object(now))) => {
            let none = Map::new();
            let seen = seen.and_then(Value::as_object).unwrap_or(&none);
            Value::Object(objects(seen, made, now))
        }
        // What the script saw there is gone. Only what it brought comes: the rest can be
        // of another entry that went. Plain values stay with the one that changed.
        (Value::Object(made), None) => {
            let none = Map::new();
            let seen = seen.and_then(Value::as_object).unwrap_or(&none);
            let is_plain = |value: &Value| !value.is_object() && !value.is_array();
            let changed = objects(seen, made, &none);
            let is_whole = changed.values().any(is_plain);
            let all = made.iter().filter_map(|(key, value)| {
                let same = (is_whole && is_plain(value)).then_some(value);
                Some((key.clone(), changed.get(key).or(same)?.clone()))
            });
            Value::Object(all.collect())
        }
        (Value::Array(made), None | Some(Value::Array(_))) => {
            let none = Vec::new();
            let now = now.and_then(Value::as_array).unwrap_or(&none);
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
