//! How a step of an update differs from what the version that is installed has in the
//! same place, whatever brought that there: a file, a folder, a script or a setting.
//! Without this an author could change a program or a hook, and the card would only say
//! that it is made. What nobody can know is not said.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};
use yebisu_gallery::setup::settings::Kind;

use super::{
    difference::difference,
    journal::{Journal, hash_of_file, parsed, settled_text, text_there},
    layers::{Layer, What},
    written::Written,
};

/// Files of one folder that are compared.
const MOST_FILES: usize = 2000;

/// Files as they would be written, by their path below a place. One without a path is that
/// place itself.
pub type Files = BTreeMap<String, Written>;

/// What is there of the version that is installed.
#[derive(Debug, PartialEq)]
pub enum Before {
    /// Nothing, or nobody can know.
    Nothing,
    Same,
    /// Something else, with the difference.
    Other(String),
    /// Something else that is no text, or too much.
    Unshown,
}

/// What the version that is installed has at a place now.
#[derive(Default)]
struct Had {
    files: BTreeMap<String, PathBuf>,
    /// Those that its scripts made. Whether the new ones make them again is not known.
    made: BTreeSet<String>,
    /// There is something that is not in the list.
    is_partly: bool,
    count: usize,
}

impl Had {
    fn of(own: &Journal, to: &Path) -> io::Result<Self> {
        let mut had = Self::default();
        for (at, leads) in own.links() {
            let is_made = !own.is_copy(leads);
            if let Ok(below) = at.strip_prefix(to) {
                had.add(leads, &below.to_string_lossy(), is_made)?;
            } else if let Ok(below) = to.strip_prefix(at) {
                had.add(&leads.join(below), "", is_made)?;
            }
        }
        for layer in own.files() {
            let Ok(below) = layer.path.strip_prefix(to) else {
                continue;
            };
            // One that the person changed is theirs by now.
            let place = layer.real();
            if hash_of_file(&place).is_ok_and(|hash| hash == layer.hash) {
                let is_made = layer.what != What::Whole;
                had.add(&place, &below.to_string_lossy(), is_made)?;
            }
        }
        Ok(had)
    }

    /// A file, or the files of a folder. No link to a folder is followed.
    fn add(&mut self, from: &Path, name: &str, is_made: bool) -> io::Result<()> {
        let mut open = vec![(name.to_owned(), from.to_owned())];
        while let Some((name, path)) = open.pop() {
            self.count += 1;
            let about = fs::metadata(&path);
            let is_folder = about.as_ref().is_ok_and(fs::Metadata::is_dir);
            if self.count > MOST_FILES || is_folder && path.is_symlink() {
                self.is_partly = true;
            } else if is_folder {
                for entry in fs::read_dir(&path)? {
                    let entry = entry?;
                    let below = entry.file_name();
                    let below = below.to_string_lossy();
                    let name = match name.as_str() {
                        "" => below.into_owned(),
                        name => format!("{name}/{below}"),
                    };
                    open.push((name, entry.path()));
                }
            } else if about.is_ok_and(|about| about.is_file()) {
                if is_made {
                    self.made.insert(name.clone());
                }
                self.files.insert(name, path);
            } else {
                self.is_partly = true;
            }
        }
        Ok(())
    }
}

/// For what a step puts at `to`. `comes` are the places of all files that the steps of the
/// new version put somewhere.
pub fn files(own: &Journal, to: &Path, new: &Files, comes: &BTreeSet<PathBuf>) -> Before {
    let Ok(had) = Had::of(own, to) else {
        return Before::Nothing;
    };
    if had.files.is_empty() {
        return Before::Nothing;
    }
    // A file in the place of a folder, or the other way round.
    if had.files.contains_key("") != new.contains_key("") {
        return Before::Unshown;
    }
    let names: BTreeSet<&String> = had.files.keys().chain(new.keys()).collect();
    let mut all = Vec::new();
    for name in names {
        let (was, is) = (had.files.get(name), new.get(name));
        let head = match (was, is) {
            (Some(was), Some(is)) if is.is_same_as(was) => continue,
            (Some(_), None) if had.made.contains(name) || comes.contains(&to.join(name)) => {
                continue;
            }
            // Something is there, and nobody looked at all of it.
            (None, _) if had.is_partly => continue,
            (None, _) => format!("{name} is new"),
            (_, None) => format!("{name} goes"),
            _ => name.clone(),
        };
        match between(was, is, &head) {
            Some(text) => all.push(text),
            None => return Before::Unshown,
        }
    }
    match all.is_empty() {
        true if had.is_partly || new.keys().any(|name| !had.files.contains_key(name)) => {
            Before::Nothing
        }
        true => Before::Same,
        false => Before::Other(all.join("\n")),
    }
}

/// For one file that is no longer, or not any more, at the place where it is started.
pub fn file(old: &Path, new: &Written) -> Before {
    if !old.is_file() {
        return Before::Nothing;
    }
    if new.is_same_as(old) {
        return Before::Same;
    }
    between(Some(&old.to_owned()), Some(new), "").map_or(Before::Unshown, Before::Other)
}

/// The difference of two files, or nothing if it cannot be shown. `name` is for one of
/// several.
fn between(old: Option<&PathBuf>, new: Option<&Written>, name: &str) -> Option<String> {
    let old = old.map(|old| text_there(old)).transpose().ok()?;
    let new = new.map(Written::text).transpose().ok()?;
    let [old, new] = [old, new].map(|text| text.flatten().unwrap_or_default());
    let head = match name {
        "" => String::new(),
        name => format!(" {name}:\n"),
    };
    Some(head + &difference(&old, &new))
}

/// What a change put into an agent's settings, of one kind.
fn brought(layer: &Layer, kind: Kind) -> Option<Value> {
    let [was, is] = match &layer.what {
        What::Setting {
            kind: of, value, ..
        } => return (*of == kind).then(|| value.clone()),
        What::Script { seen, made } => {
            [seen, made].map(|path| fs::read_to_string(path).unwrap_or_default())
        }
        What::Whole => {
            let now = text_there(&layer.real()).ok()??;
            let before = layer.before.as_ref();
            let before = before.and_then(|path| fs::read_to_string(path).ok());
            [before.unwrap_or_default(), now]
        }
    };
    let [was, is] = [was, is].map(|text| parsed(&text).ok());
    let (was, is) = (was?, is?);
    match kind {
        Kind::StatusLine => {
            let line = is.get("statusLine");
            line.filter(|line| was.get("statusLine") != Some(line))
                .cloned()
        }
        Kind::Hooks => {
            let groups = |all: &Map<String, Value>, event: &str| -> Vec<Value> {
                let groups = all
                    .get("hooks")
                    .and_then(|hooks| hooks.get(event)?.as_array());
                groups.cloned().unwrap_or_default()
            };
            let events = is.get("hooks")?.as_object()?.keys();
            let new = events.filter_map(|event| {
                let old = groups(&was, event);
                let mut new = groups(&is, event);
                new.retain(|group| !old.contains(group));
                (!new.is_empty()).then(|| (event.clone(), new.into()))
            });
            let new: Map<String, Value> = new.collect();
            (!new.is_empty()).then(|| new.into())
        }
    }
}

/// For what goes into an agent's settings. `all` are the values of this kind for this
/// file in the new version, and `at` says which of them is meant. Those of the old one
/// that are not among them are taken for what the new ones replace, in their order.
pub fn setting(own: &Journal, path: &Path, kind: Kind, all: &[Value], at: usize) -> Before {
    let now = text_there(path).ok().flatten();
    // What somebody took out since is not there.
    let is_there = |value: &Value| {
        let settled = settled_text(now.clone(), kind, value, &own.both());
        matches!(settled, Ok(None))
    };
    let place = super::journal::real(path);
    let old = own.files().filter(|layer| layer.real() == place);
    let old = old.filter_map(|layer| brought(layer, kind));
    let old: Vec<Value> = old.filter(is_there).collect();
    let Some(new) = all.get(at) else {
        return Before::Nothing;
    };
    if old.contains(new) {
        return Before::Same;
    }
    let count = all.iter().take(at).filter(|one| !old.contains(one)).count();
    let mut gone = old.iter().filter(|one| !all.contains(one));
    let Some(old) = gone.nth(count) else {
        return Before::Nothing;
    };
    let text = |value: &Value| serde_json::to_string_pretty(value).unwrap_or_default();
    Before::Other(difference(&text(old), &text(new)))
}

#[cfg(test)]
#[path = "before_tests.rs"]
mod tests;
