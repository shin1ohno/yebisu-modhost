//! Bindings of an entry in the person's keys.json. Herdr applies the file as a
//! whole or not at all, so nothing goes in that it cannot read, and no key of
//! the person is replaced.

use std::{fs, path::Path};

use indexmap::IndexMap;
use serde_json::Value;

use super::{Record, rename::Renames};
use crate::{
    Result, disk,
    place::json::{self, Dict},
};

/// The names an entry's things got, for its bindings.
pub struct Names<'a> {
    pub mods: &'a IndexMap<String, String>,
    pub renames: Renames,
    pub layouts: &'a IndexMap<String, String>,
    /// The layout that shows the entry's mods here.
    pub window: Option<&'a str>,
    /// The entry's only layout, if it has no other way in.
    pub only_layout: Option<&'a str>,
}

/// A binding that was added: section and chord.
pub type Added = Vec<(String, String)>;

/// What keys.json has.
#[derive(Clone, Debug)]
pub enum Bindings {
    /// There is no such file. Herdr would write its own at its first start.
    Missing,
    /// Herdr applies nothing of it, and nobody but the person can tell why.
    Unreadable,
    Read(Dict),
}

impl Bindings {
    pub fn of(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => Self::read(&text),
            Err(_) if !path.exists() => Self::Missing,
            Err(_) => Self::Unreadable,
        }
    }

    fn read(text: &str) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        match serde_json::from_str(text) {
            Ok(Value::Object(all)) => Self::Read(all),
            _ => Self::Unreadable,
        }
    }

    /// Without what an entry added.
    pub fn without(self, record: &Record) -> Self {
        let Self::Read(mut all) = self else {
            return self;
        };
        for (section, chord) in &record.keys {
            if let Some(Value::Object(binds)) = all.get_mut(section) {
                binds.shift_remove(chord);
            }
        }
        Self::Read(without_empty(all))
    }
}

/// Whether Herdr can read a chord: words with modifiers before one key.
pub fn is_chord(chord: &str) -> bool {
    let modifiers = [
        "ctrl",
        "alt",
        "shift",
        "fn",
        "cmd",
        "super",
        "win",
        "secondary",
    ];
    let is_stroke = |stroke: &str| {
        let (before, key) = match stroke {
            "-" => ("", "-"),
            stroke => match stroke.strip_suffix("--") {
                Some(before) => (before, "-"),
                None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
            },
        };
        let is_modifier = |word: &str| modifiers.contains(&word.to_lowercase().as_str());
        let is_plain = before.is_empty() && !stroke.starts_with('-') || stroke == "-";
        !key.is_empty() && (is_plain || before.split('-').all(is_modifier))
    };
    let mut strokes = chord.split_whitespace().peekable();
    chord != "ctrl-alt-shift-escape" && strokes.peek().is_some() && strokes.all(is_stroke)
}

fn section_of(section: &str, names: &Names<'_>) -> Option<String> {
    let (head, name) = section.split_once(':').unwrap_or((section, ""));
    Some(match head {
        "mod" => {
            let name = names.mods.get(name).map_or(name, String::as_str);
            format!("mod:{name}")
        }
        // A mod's keys for its author's layout work in the one that shows it here.
        "layout" => {
            let own = names.layouts.get(name).map(String::as_str);
            format!("layout:{}", own.or(names.window).unwrap_or(name))
        }
        // A layout's keys apply while it shows.
        _ if section == "global" => match names.only_layout {
            Some(layout) => format!("layout:{layout}"),
            None => section.to_owned(),
        },
        _ if section == "terminal" => section.to_owned(),
        _ => return None,
    })
}

fn rename_action(action: &Value, names: &Names<'_>) -> Result<Value> {
    let mut action = match names.renames.action(&json::line(action)) {
        Some(text) => serde_json::from_str(&text)?,
        None => action.clone(),
    };
    for (from, to) in names.layouts {
        if action.as_str() == Some(&format!("layout.switch:{from}")) {
            action = format!("layout.switch:{to}").into();
        }
    }
    Ok(action)
}

/// Adds the bindings and says which ones came in.
pub fn add(
    have: &Bindings,
    keys: &IndexMap<String, Dict>,
    names: &Names<'_>,
    shipped: &str,
    notes: &mut Vec<String>,
) -> Result<(Added, Option<Value>)> {
    let mut added = Added::new();
    if keys.is_empty() {
        return Ok((added, None));
    }
    let have = match have {
        Bindings::Missing => &Bindings::read(shipped),
        have => have,
    };
    let Bindings::Read(all) = have else {
        notes.push("keys.json cannot be read, so no keys were added".to_owned());
        return Ok((added, None));
    };
    let mut all = all.clone();
    for (section, binds) in keys {
        let Some(to) = section_of(section, names) else {
            continue;
        };
        for (chord, action) in binds {
            if !is_chord(chord) {
                notes.push(format!("key {chord:?} is not a key"));
                continue;
            }
            let action = rename_action(action, names)?;
            let have = all.entry(to.clone()).or_insert_with(|| Dict::new().into());
            let Value::Object(have) = have else {
                continue;
            };
            match have.get(chord) {
                Some(old) if *old != action => {
                    notes.push(format!("{to} {chord} keeps {old}; wanted {action}"));
                }
                Some(_) => {}
                None => {
                    have.insert(chord.clone(), action);
                    added.push((to.clone(), chord.clone()));
                }
            }
        }
    }
    Ok((added, Some(without_empty(all).into())))
}

/// Takes the bindings of an entry out again.
pub fn remove(path: &Path, record: &Record) -> Result<()> {
    if record.keys.is_empty() {
        return Ok(());
    }
    match Bindings::of(path).without(record) {
        Bindings::Read(all) => disk::write_json(path, &all),
        _ => Ok(()),
    }
}

fn without_empty(all: Dict) -> Dict {
    let is_kept = |section: &str, binds: &Value| {
        json::is_true(Some(binds)) || ["global", "terminal"].contains(&section)
    };
    all.into_iter()
        .filter(|(section, binds)| is_kept(section, binds))
        .collect()
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
