//! How a step of an update differs from what the version that is installed has in the
//! same place. Without this an author could change a program or a hook, and the card
//! would only say that it is made.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;
use yebisu_gallery::setup::settings::Kind;

use super::{
    difference::difference,
    journal::{Journal, hash_of_file, real, text_there},
    layers::What,
    made::is_same_file,
};

/// Files of one folder that are compared.
const MOST_FILES: usize = 2000;

/// What is there of the version that is installed.
#[derive(Debug, PartialEq)]
pub enum Before {
    Nothing,
    Same,
    /// Something else, with the difference.
    Other(String),
    /// Something else that is no text, or too much.
    Unshown,
}

/// For a file that goes to `path`. One that the person changed is theirs by now.
pub fn file(own: &Journal, from: &Path, path: &Path) -> Before {
    let place = real(path);
    let mut layers = own.files().filter(|layer| layer.real() == place);
    let hash = hash_of_file(&place).ok();
    if !layers.any(|layer| hash.as_ref() == Some(&layer.hash)) {
        return Before::Nothing;
    }
    match is_same_file(from, &place) {
        true => Before::Same,
        false => between(&place, from, "").map_or(Before::Unshown, Before::Other),
    }
}

/// The difference of two files, or nothing if it cannot be shown. `name` is for one of
/// several.
fn between(old: &Path, new: &Path, name: &str) -> Option<String> {
    let old = text_there(old).ok()?.unwrap_or_default();
    let new = text_there(new).ok()?.unwrap_or_default();
    let head = match name {
        "" => String::new(),
        name => format!(" {name}:\n"),
    };
    Some(head + &difference(&old, &new))
}

/// For a folder. `old` is the copy that the entry keeps of the one before.
pub fn folder(own: &Journal, old: &Path, new: &Path) -> Before {
    if !own.links().any(|(_, to)| to.starts_with(old)) {
        return Before::Nothing;
    }
    let (Ok(Some(was)), Ok(Some(is))) = (files_in(old), files_in(new)) else {
        return Before::Unshown;
    };
    let names = was.keys().chain(is.keys());
    let names: std::collections::BTreeSet<&String> = names.collect();
    let mut all = Vec::new();
    for name in names {
        let (was, is) = (was.get(name), is.get(name));
        if was.zip(is).is_some_and(|(was, is)| is_as(was, is)) {
            continue;
        }
        let head = match (was, is) {
            (None, _) => format!("{name} is new"),
            (_, None) => format!("{name} goes"),
            _ => name.clone(),
        };
        let nothing = PathBuf::new();
        let (was, is) = (was.unwrap_or(&nothing), is.unwrap_or(&nothing));
        match between(was, is, &head) {
            Some(text) => all.push(text),
            None => return Before::Unshown,
        }
    }
    match all.is_empty() {
        true => Before::Same,
        false => Before::Other(all.join("\n")),
    }
}

fn is_as(one: &Path, other: &Path) -> bool {
    match (fs::read_link(one), fs::read_link(other)) {
        (Ok(one), Ok(other)) => one == other,
        (Err(_), Err(_)) => is_same_file(one, other),
        _ => false,
    }
}

/// The files of a folder by their names in it; nothing if there are too many. No link
/// is followed.
fn files_in(folder: &Path) -> io::Result<Option<BTreeMap<String, PathBuf>>> {
    let mut out = BTreeMap::new();
    let mut open = vec![(String::new(), folder.to_owned())];
    let mut count = 0;
    while let Some((below, folder)) = open.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            count += 1;
            if count > MOST_FILES {
                return Ok(None);
            }
            let name = format!("{below}{}", entry.file_name().to_string_lossy());
            match entry.file_type()?.is_dir() {
                true => open.push((name + "/", entry.path())),
                false => drop(out.insert(name, entry.path())),
            }
        }
    }
    Ok(Some(out))
}

/// For what goes into an agent's settings. `all` are the values of this kind for this
/// file in the new version, and `at` says which of them is meant. Those of the old one
/// that are not among them are taken for what the new ones replace, in their order.
pub fn setting(own: &Journal, path: &Path, kind: Kind, all: &[Value], at: usize) -> Before {
    let place = real(path);
    let old: Vec<&Value> = own
        .files()
        .filter(|layer| layer.real() == place)
        .filter_map(|layer| match &layer.what {
            What::Setting {
                kind: of, value, ..
            } if *of == kind => Some(value),
            _ => None,
        })
        .collect();
    let Some(new) = all.get(at) else {
        return Before::Nothing;
    };
    if old.contains(&new) {
        return Before::Same;
    }
    let count = all.iter().take(at).filter(|one| !old.contains(one)).count();
    let mut gone = old.into_iter().filter(|one| !all.contains(one));
    let Some(old) = gone.nth(count) else {
        return Before::Nothing;
    };
    let text = |value: &Value| serde_json::to_string_pretty(value).unwrap_or_default();
    Before::Other(difference(&text(old), &text(new)))
}

#[cfg(test)]
#[path = "before_tests.rs"]
mod tests;
