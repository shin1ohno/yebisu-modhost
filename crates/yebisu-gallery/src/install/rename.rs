//! Giving mods other names where their own are taken. This is what Herdr's
//! `mod.clone` rewrites, and commands and the names in `mod.open` too. Names
//! that a script makes at run time escape it.
//!
//! A text is read once for all names: an entry can have hundreds of mods.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use serde_json::Value;

/// New names by old ones.
#[derive(Clone, Debug, Default)]
pub struct Renames {
    names: BTreeMap<String, String>,
    /// Of an old name, in bytes.
    longest: usize,
}

const QUOTES: [char; 3] = ['"', '\'', '`'];

impl Renames {
    /// Names that stay are left out.
    pub fn new<'a>(names: impl IntoIterator<Item = (&'a String, &'a String)>) -> Self {
        let names = names.into_iter().filter(|(from, to)| from != to);
        Self::all(names.map(|(from, to)| (from.clone(), to.clone())).collect())
    }

    fn all(names: BTreeMap<String, String>) -> Self {
        Self {
            longest: names.keys().map(String::len).max().unwrap_or_default(),
            names,
        }
    }

    /// Which of these mods a text names so that a new name would be written into it.
    pub fn mentioned(names: &BTreeSet<String>, text: &str) -> BTreeSet<String> {
        let pairs = names.iter().map(|name| (name.clone(), name.clone()));
        let all = Self::all(pairs.collect());
        let found = all.places(text, false).into_iter();
        found.map(|(_, name)| name.to_owned()).collect()
    }

    /// The text with the new names, if it has one of the old ones.
    pub fn text(&self, text: &str) -> Option<String> {
        self.write(text, false)
    }

    /// The same for a binding in keys.json, as one line of JSON. Everything there
    /// that begins like a command of the mod is one.
    pub fn action(&self, text: &str) -> Option<String> {
        self.write(text, true)
    }

    fn write(&self, text: &str, is_action: bool) -> Option<String> {
        let mut places = self.places(text, is_action);
        if places.is_empty() {
            return None;
        }
        places.sort_by_key(|(place, _)| (place.start, place.end));
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for (place, to) in places {
            if place.start >= done {
                out.push_str(&text[done..place.start]);
                out.push_str(to);
                done = place.end;
            }
        }
        out.push_str(&text[done..]);
        Some(out)
    }

    fn to(&self, name: &str) -> Option<&str> {
        self.names.get(name).map(String::as_str)
    }

    /// Where old names stand, each with the new one.
    fn places(&self, text: &str, is_action: bool) -> Vec<(Range<usize>, &str)> {
        let mut places = Vec::new();
        if self.names.is_empty() {
            return places;
        }
        for (at, folder) in text.match_indices("mods/") {
            let start = at + folder.len();
            let rest = text.as_bytes().get(start..).unwrap_or_default();
            let end = rest.iter().take(self.longest + 1).position(|b| *b == b'/');
            if let Some(length) = end
                && let Some(to) = self.to(&text[start..start + length])
            {
                places.push((start..start + length, to));
            }
        }
        for quote in QUOTES {
            let mut before = None;
            for (at, _) in text.match_indices(quote) {
                if let Some(open) = before.replace(at)
                    && let Some((place, to)) = self.quoted(text, open..at, is_action)
                {
                    places.push((place, to));
                }
            }
        }
        places
    }

    /// The name in a text between two quotes; `place` begins with the first one.
    fn quoted(
        &self,
        text: &str,
        place: Range<usize>,
        is_action: bool,
    ) -> Option<(Range<usize>, &str)> {
        let (before, start) = (&text[..place.start], place.start + 1);
        let inner = &text[start..place.end];
        for head in ["mods/", "mod.open:"] {
            if let Some(name) = inner.strip_prefix(head)
                && let Some(to) = self.to(name)
            {
                return Some((start + head.len()..place.end, to));
            }
        }
        if let Some(to) = self.to(inner)
            && (is_key_of_a_mod(before) || is_call_of_open(before))
        {
            return Some((start..place.end, to));
        }
        if let Some((name, command)) = inner.rsplit_once('.')
            && is_command(command)
            && let Some(to) = self.to(name)
        {
            return Some((start..start + name.len(), to));
        }
        if !is_action {
            return None;
        }
        let mut heads = inner.match_indices('.').map(|(at, _)| at);
        heads.find_map(|end| Some((start..start + end, self.to(&inner[..end])?)))
    }
}

fn is_command(word: &str) -> bool {
    let is_part = |c: char| c.is_alphanumeric() || ['_', '-'].contains(&c);
    word.starts_with(|c: char| c.is_ascii_lowercase()) && word.chars().all(is_part)
}

/// `mod: ` with and without quotes and the space.
fn is_key_of_a_mod(before: &str) -> bool {
    let before = before.strip_suffix(' ').unwrap_or(before);
    before.strip_suffix(':').is_some_and(|before| {
        let mut keys = ["mod", "\"mod\"", "'mod'"].iter();
        keys.any(|key| before.ends_with(key))
    })
}

/// `mod.open", { name: `
fn is_call_of_open(before: &str) -> bool {
    let quoted = |text: &'_ str| text.strip_suffix(['"', '\'']).unwrap_or(text).len();
    let is_open = || {
        let text = before.trim_end().strip_suffix(':')?.trim_end();
        let text = text[..quoted(text)].strip_suffix("name")?;
        let text = text[..quoted(text)].trim_end().strip_suffix('{')?;
        let text = text.trim_end().strip_suffix(',')?.trim_end();
        Some(text.strip_suffix(QUOTES)?.ends_with("mod.open"))
    };
    is_open().unwrap_or_default()
}

/// A layout, or props, with the mods' new names.
pub fn rename_mods(value: &Value, new_name: &dyn Fn(&str) -> String) -> Value {
    let named = |value: &Value| match value {
        Value::String(name) => new_name(name).into(),
        other => other.clone(),
    };
    match value {
        Value::Object(dict) => dict
            .iter()
            .map(|(key, value)| {
                let value = match (key.as_str(), value) {
                    ("mod" | "toast" | "terminal_menu", Value::String(_)) => named(value),
                    ("link_handlers", Value::Array(names)) => names.iter().map(named).collect(),
                    _ => rename_mods(value, new_name),
                };
                (key.clone(), value)
            })
            .collect(),
        Value::Array(values) => values
            .iter()
            .map(|value| rename_mods(value, new_name))
            .collect(),
        plain => plain.clone(),
    }
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
