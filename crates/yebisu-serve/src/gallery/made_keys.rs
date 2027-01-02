//! What a script made of the keys of Herdr. Those in the entry's own list are in already, as
//! far as they were free, and those of a mod that does not come would do nothing. What is
//! left is asked for.

use std::collections::BTreeSet;

use serde_json::{Map, Value};

/// The keys with what a script changed, and the mods whose keys are not among that.
#[derive(Debug, PartialEq)]
pub(super) struct Keys {
    pub all: Map<String, Value>,
    pub without: BTreeSet<String>,
}

/// `seen` is what the script got. `is_own` tells the keys in the entry's list by their
/// section, and `others` are the mods that do not come.
pub(super) fn changed(
    seen: &Map<String, Value>,
    made: &Map<String, Value>,
    is_own: &dyn Fn(&str, &str) -> bool,
    others: &BTreeSet<String>,
) -> Keys {
    let mut without = BTreeSet::new();
    let mut all = Map::new();
    for (section, now) in made {
        let Value::Object(now) = now else {
            all.insert(section.clone(), now.clone());
            continue;
        };
        let had = seen.get(section).and_then(Value::as_object);
        let of = section.strip_prefix("mod:");
        let mut keys = Map::new();
        for (key, action) in now {
            let old = had.and_then(|had| had.get(key));
            let of = of.filter(|name| others.contains(*name));
            let other = of.or_else(|| {
                others
                    .iter()
                    .map(String::as_str)
                    .find(|name| runs(action, name))
            });
            let is_new = old != Some(action);
            if is_new && let Some(name) = other {
                without.insert(name.to_owned());
            }
            let kept = match is_new && (other.is_some() || is_own(section, key)) {
                true => old,
                false => Some(action),
            };
            if let Some(action) = kept {
                keys.insert(key.clone(), action.clone());
            }
        }
        if !keys.is_empty() || had.is_some() {
            all.insert(section.clone(), keys.into());
        }
    }
    Keys { all, without }
}

/// Whether a key does something with this mod.
fn runs(action: &Value, name: &str) -> bool {
    let command = action.get("command").unwrap_or(action);
    let command = command.as_str().unwrap_or_default();
    let is_of = |command: &str| {
        command
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('.'))
    };
    let args = action.get("args");
    let args = ["name", "mod"].map(|key| args.and_then(|args| args.get(key)?.as_str()));
    is_of(command) || command.strip_prefix("mod.open:") == Some(name) || args.contains(&Some(name))
}

#[cfg(test)]
#[path = "made_keys_tests.rs"]
mod tests;
