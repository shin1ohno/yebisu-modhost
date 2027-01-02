//! What the steps of an entry wrote into Herdr's folder beside its mods: data, tools,
//! backgrounds, a list of programs. It is taken over as what they left in the home folder
//! is, with one difference: Herdr and the mods write there all the time, so folders are real
//! ones and files are files, as far as they are not large. What is not taken over is named,
//! but for copies of what was there.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use serde_json::Value;
use yebisu_gallery::{
    place::{json, layout, text::Pattern},
    setup::{Place, Work, settings::app_home::USUAL},
    tree::{Room, Tree},
};

use super::{
    journal::{parsed, text_there, written},
    made::{APP, Left, Search, is_same_file, leads_to_entry},
    made_keys::changed,
    without::Without,
    words::names,
};
use crate::Result;

/// A file that is larger is linked and not copied.
pub(super) const MOST_COPIED: u64 = 1 << 20;
/// Folders whose folders are real ones too, because a mod saves its own files there.
const DATA: &str = "data";
/// A new folder with more than this comes as one link.
pub(super) const MOST_FILES: usize = 200;
/// What is ours or Herdr's there, and never comes from an entry.
const OURS: [&str; 5] = [
    ".gallery-stage",
    ".gallery.json",
    "herdr-app.sock",
    "installed.json",
    "mods-stopped",
];
/// What a script only needs while it runs, or keeps for itself, ends in such a word, maybe
/// with a time after it. Many pictures and programs only have one of them in their names.
static LEAVING: LazyLock<Pattern> = LazyLock::new(|| {
    const WORDS: &str = "backups?|bak|downloads?|lock|log|old|orig|part|pid|rej|sock|stage|staging|swp|temp|temporary|tmp";
    const TIME: &str = r"[._-]?\d[\dtz:._-]*";
    Pattern::new(format!(
        r"~$|(?:^|[._-])(?:{WORDS})(?:{TIME})?$|^\.?(?:backups?|temp|tmp)[_-][^.]*$|^\.?tmp\.[^.]{{6,}}$"
    ))
});

/// Everything that was found in Herdr's folder.
#[derive(Default)]
pub(super) struct InApp {
    pub left: Vec<Left>,
    /// What is not taken over, in words for the person.
    pub not_taken: Vec<String>,
    /// The same only by their names.
    leavings: Vec<String>,
    /// Mods that the steps made, that are no part of the entry and not there from before.
    others: BTreeSet<String>,
}

fn is_leaving(name: &str) -> bool {
    LEAVING.is_in(&name.to_lowercase())
}

/// Whether the mods have what they save in this folder, which is one below `data`.
pub(super) fn is_data(below: &str) -> bool {
    below.split('/').next() == Some(DATA)
}

/// Puts what a script wrote at the usual path into the iPad's folder, where it replaced the
/// link there by a folder of its own.
pub(super) fn bring_together(home: &Path) -> Result<()> {
    let usual = home.join(USUAL);
    if usual.symlink_metadata().is_ok_and(|about| about.is_dir()) {
        move_into(&usual, &home.join(APP))?;
        yebisu_gallery::remove(&usual)?;
    }
    Ok(())
}

fn move_into(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let there = to.join(entry.file_name());
        let is_folder = |path: &Path| path.symlink_metadata().is_ok_and(|about| about.is_dir());
        if is_folder(&entry.path()) && is_folder(&there) {
            move_into(&entry.path(), &there)?;
            continue;
        }
        yebisu_gallery::remove(&there)?;
        fs::rename(entry.path(), there)?;
    }
    Ok(())
}

impl Search<'_> {
    /// Files and folders that the steps made or changed there.
    pub(super) fn in_app(&mut self, home: &Path, person: &Without) -> Result<InApp> {
        let app = home.join(APP);
        let mut out = InApp::default();
        let comes = self.planned();
        // What else is not taken over depends on these.
        if app.join("mods").is_dir() {
            self.mods(&app.join("mods"), &mut out)?;
        }
        let mut open = vec![String::new()];
        while let Some(below) = open.pop() {
            for (name, made, is_folder) in self.names(&app.join(&below))? {
                let path = match below.as_str() {
                    "" => name.clone(),
                    below => format!("{below}/{name}"),
                };
                let is_known = OURS.contains(&path.as_str()) || path == "mods";
                if is_known || self.is_copy(&made) {
                    continue;
                }
                if let Some(own) = comes.get(&path) {
                    if !is_folder && !is_same_file(own, &made) {
                        out.not_taken.push(format!(
                            "{path}, because the entry brings that file as it is"
                        ));
                    }
                    continue;
                }
                if is_leaving(&name) {
                    out.leavings.push(path);
                    continue;
                }
                if is_folder && self.is_open(&path, &made, person)? {
                    open.push(path);
                    continue;
                }
                if is_folder && !self.has_file(&made)? {
                    continue;
                }
                self.one(&path, &made, person, &mut out)?;
            }
        }
        if !out.leavings.is_empty() {
            out.leavings.sort();
            out.not_taken.push(format!(
                "{}, because these are names of backups and temporary files",
                names(&out.leavings)
            ));
        }
        Ok(out)
    }

    /// Whether a folder is a real one there, with what the steps made in it. Those at the
    /// top are for everybody, and below `data` the mods save what they have to keep.
    fn is_open(&mut self, below: &str, made: &Path, person: &Without) -> Result<bool> {
        let real = self.places.app.join(below);
        if person.is_folder(&real) {
            return Ok(!leads_to_entry(&real, &self.places.setups()));
        }
        let is_data = is_data(below);
        Ok(match below.split('/').count() {
            1 => is_data || self.names(made)?.len() <= MOST_FILES,
            2 if is_data => true,
            _ => is_data && self.counts(made)? <= MOST_FILES,
        })
    }

    /// One file, or a folder that comes as a whole.
    fn one(&self, path: &str, made: &Path, person: &Without, out: &mut InApp) -> Result<()> {
        let real = self.places.app.join(path);
        let full = format!("{APP}/{path}");
        let seen = self.folder.join("seen").join(&full);
        let stem = |folder: &str| {
            let name = path.strip_prefix(folder)?.strip_prefix('/')?;
            name.strip_suffix(".json")
                .filter(|name| !name.contains('/'))
        };
        let is_there = person.is_there(&real);
        if let Some(name) = stem("layouts") {
            let own = self.look.plan.layouts.get(name);
            if own.is_some_and(|own| json::load(made).as_ref() == Some(own)) {
                return Ok(());
            }
            // The entry has windows of its own, and nothing changes what the person set up.
            if own.is_some() || is_there {
                out.not_taken.push(format!(
                    "{path}, because the entry is shown in a layout of its own"
                ));
                return Ok(());
            }
            let lacks = json::load(made).map(|made| self.lacks(&made));
            let lacks = lacks.unwrap_or_default();
            if !lacks.is_empty() {
                out.not_taken.push(format!(
                    "{path}, because it shows mods that do not come with this entry: {}",
                    names(&lacks)
                ));
                return Ok(());
            }
        }
        if let Some(own) = stem("themes").and_then(|name| self.look.plan.themes.get(name)) {
            if json::load(made) != json::load(own) {
                out.not_taken.push(format!(
                    "{path}, because the entry brings that theme as a file"
                ));
            }
            return Ok(());
        }
        if path == "keys.json" && !self.has_keys(&seen, made, out)? {
            return Ok(());
        }
        if is_there && person.has_same(&real, &made.to_owned().into()) {
            return Ok(());
        }
        let is_change = is_there && seen.is_file();
        out.left.push(Left {
            path: full,
            is_change,
        });
        Ok(())
    }

    /// The mods that a layout shows and that are not there by these names.
    fn lacks(&self, shown: &Value) -> Vec<String> {
        let is_there = |name: &&str| match self.look.plan.mods.contains_key(*name) {
            true => self.look.name_here(name) == *name,
            false => {
                let all = [self.places.app.clone(), self.places.defaults()];
                all.iter()
                    .any(|folder| folder.join("mods").join(name).is_dir())
            }
        };
        let all = layout::refs(shown).into_iter();
        let all: BTreeSet<&str> = all.filter(|name| !is_there(name)).collect();
        all.into_iter().map(str::to_owned).collect()
    }

    /// Whether a script made more of the keys than what comes with the entry anyway. Only
    /// that stays in what it made.
    fn has_keys(&self, seen: &Path, made: &Path, out: &mut InApp) -> Result<bool> {
        let Some(text) = text_there(made).ok().flatten() else {
            return Ok(false);
        };
        let Ok(now) = parsed(&text) else {
            return Ok(true);
        };
        let seen = text_there(seen).ok().flatten();
        let seen = seen.and_then(|seen| parsed(&seen).ok()).unwrap_or_default();
        let own = &self.look.plan.keys;
        let is_own =
            |section: &str, key: &str| own.get(section).is_some_and(|keys| keys.contains_key(key));
        let keys = changed(&seen, &now, &is_own, &out.others);
        if !keys.without.is_empty() {
            let of: Vec<String> = keys.without.into_iter().collect();
            out.not_taken.push(format!(
                "keys of {}, because these would do nothing without the mod",
                names(&of)
            ));
        }
        if keys.all != now {
            yebisu_gallery::write(made, written(&keys.all, &text)?.as_bytes())?;
        }
        Ok(keys.all != seen)
    }

    /// Whether it is a copy of a file that the steps got, as scripts keep one.
    fn is_copy(&self, made: &Path) -> bool {
        let seen = self.folder.join("seen").join(APP);
        let mut all = ["", "layouts", "themes"].iter().flat_map(|folder| {
            let all = fs::read_dir(seen.join(folder))
                .into_iter()
                .flatten()
                .flatten();
            all.map(|one| one.path()).collect::<Vec<PathBuf>>()
        });
        all.any(|seen| is_same_file(&seen, made))
    }

    /// What else the steps put into the folder of the mods. A mod that is no part of the
    /// entry would run without having been approved.
    fn mods(&mut self, folder: &Path, out: &mut InApp) -> Result<()> {
        for (name, made, is_folder) in self.names(folder)? {
            let plan = &self.look.plan;
            let mut beside = plan.beside.keys().filter_map(|path| path.split('/').next());
            let is_known = plan.mods.contains_key(&name) || beside.any(|top| top == name);
            if is_known || name.starts_with('.') {
                continue;
            }
            if is_leaving(&name) {
                out.leavings.push(format!("mods/{name}"));
                continue;
            }
            let is_mod = ["main.js", "mod.json"]
                .iter()
                .any(|file| made.join(file).is_file());
            if is_folder && !is_mod && !self.has_file(&made)? {
                continue;
            }
            if !self.places.app.join("mods").join(&name).is_dir() {
                out.others.insert(name.clone());
            }
            out.not_taken.push(match is_mod {
                true => format!("mods/{name}, because that mod is no part of this entry"),
                false => format!("mods/{name}, because it belongs to no mod of this entry"),
            });
        }
        Ok(())
    }

    /// The files that come from the entry's own, by their paths in Herdr's folder.
    fn planned(&self) -> BTreeMap<String, PathBuf> {
        let plan = &self.look.plan;
        let files = |(folder, tree): (&String, &Tree)| -> Vec<(String, PathBuf)> {
            let files = tree.files().iter();
            files
                .map(|file| {
                    (
                        format!("{folder}/{}", file.below.display()),
                        file.path.clone(),
                    )
                })
                .collect()
        };
        let mut all: BTreeMap<String, PathBuf> = plan.assets.iter().flat_map(files).collect();
        all.extend(plan.pictures.clone());
        for step in &self.look.setup.steps {
            let Work::Copy {
                from: Place::Repository(from),
                to: Place::App(to),
            } = &step.work
            else {
                continue;
            };
            let (from, to) = (self.look.root.join(from), to.trim_end_matches('/'));
            if from.is_dir() {
                // A script can have made more in the same folder.
                let tree = Tree::list(&from, &self.look.root, &mut Room::default());
                all.extend(files((&to.to_owned(), &tree.unwrap_or_default())));
            } else {
                all.insert(to.to_owned(), from);
            }
        }
        all
    }

    /// The names in a folder and below it, as far as they are few.
    pub(super) fn counts(&mut self, folder: &Path) -> Result<usize> {
        let mut open = vec![folder.to_owned()];
        let mut count = 0;
        while let Some(folder) = open.pop() {
            for (_, path, is_folder) in self.names(&folder)? {
                count += 1;
                if is_folder {
                    open.push(path);
                }
            }
            if count > MOST_FILES {
                break;
            }
        }
        Ok(count)
    }
}

#[cfg(test)]
#[path = "in_app_tests.rs"]
mod tests;
