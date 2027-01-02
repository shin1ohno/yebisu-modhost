//! Puts a plan into Herdr's app home and takes it out again.
//!
//! What an entry added is written down in `.gallery.json` before anything is
//! written, so that an installation cut short can be undone. Mod folders come
//! last, each renamed into place whole: the layouts that show them exist by
//! then, so the app docks nothing by itself.

mod job;
mod keys;
mod rename;
mod stage;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use stage::{MOST_TRIES, Made, Staged};

use crate::{
    Result,
    disk::{self, files_in},
    place::{Shipped, files::names, json::Dict},
};

/// Layouts the app has by itself.
pub const SHIPPED_LAYOUTS: [&str; 3] = ["main", "terminals", "win98"];

/// What one entry added to the home.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// Not finished: it has to be undone.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// By the names they have in the entry.
    pub mods: IndexMap<String, InstalledMod>,
    pub layouts: IndexMap<String, String>,
    pub themes: IndexMap<String, bool>,
    /// Files, by their path in the home.
    pub assets: Vec<String>,
    /// Section and chord.
    pub keys: Vec<(String, String)>,
    /// Keys of Herdr's in a terminal that step aside: the chord, what it did and
    /// what it does now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lent: Vec<(String, Value, Value)>,
    /// The ways to open it, the best first.
    pub entries: Vec<Opener>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InstalledMod {
    /// Its folder in `mods`.
    pub to: String,
    pub hash: String,
    /// It was there already, from another entry.
    #[serde(default)]
    pub shared: bool,
    /// Names of other mods were changed in it, so it is no longer what `hash`
    /// says and only its own entry can use it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rewritten: bool,
    /// The other repository it came from, and the commit of that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

/// A command of the app that shows an entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opener {
    pub open: String,
    pub args: Dict,
    pub rule: String,
    #[serde(rename = "mod", skip_serializing_if = "String::is_empty")]
    pub of: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The layout that has to show first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
}

pub type Records = IndexMap<String, Record>;

/// The folders of an entry's mods in the app, by their names in the entry.
pub type Names = BTreeMap<String, String>;

/// What is known of an entry on this host beside its plan.
#[derive(Clone, Copy, Debug, Default)]
pub struct Known<'a> {
    /// The names that its mods have, or had when it was stopped. They get them again
    /// unless somebody else took one meanwhile.
    pub names: Option<&'a Names>,
    /// What its steps made, and nothing for an entry without a command. One with a
    /// command shares no mod with others, whatever that makes: else a name would change
    /// after the person read it.
    pub made: Option<&'a Made>,
}

/// What becomes of the side that a mod's mod.json asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Docking {
    /// The app may dock the entry's own mods into the layout on screen.
    Own,
    /// It docks nothing: a layout of its own shows each of them.
    Never,
}

/// Herdr's app home.
#[derive(Clone, Debug)]
pub struct Home(PathBuf);

impl Home {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    fn records_file(&self) -> PathBuf {
        self.0.join(".gallery.json")
    }

    pub fn records(&self) -> Result<Records> {
        disk::read_json(&self.records_file())
    }

    fn keep(&self, records: &Records) -> Result<()> {
        if records.is_empty() {
            return disk::remove(&self.records_file());
        }
        disk::write_json(&self.records_file(), records)
    }

    fn mod_folder(&self, name: &str) -> PathBuf {
        self.0.join("mods").join(name)
    }

    fn layout_file(&self, name: &str) -> PathBuf {
        self.0.join("layouts").join(format!("{name}.json"))
    }

    fn theme_file(&self, name: &str) -> PathBuf {
        self.0.join("themes").join(format!("{name}.json"))
    }

    fn keys_file(&self) -> PathBuf {
        self.0.join("keys.json")
    }

    /// Undoes what was cut short. Call it before anything else.
    pub fn repair(&self) -> Result<Vec<String>> {
        disk::remove(&self.stage_folder())?;
        let records = self.records()?;
        let broken: Vec<String> = records
            .into_iter()
            .filter(|(_, record)| record.pending)
            .map(|(id, _)| id)
            .collect();
        for id in &broken {
            self.remove(id)?;
        }
        Ok(broken)
    }

    /// Puts aside every mod that no entry brought: the person's own, what mods wrote
    /// there, and those that Herdr ships. It writes these anew when it starts, and
    /// one that a mod changed it would keep as `<name>-edited` and run. Returns the
    /// names of the others.
    pub fn set_aside(&self, shipped: &Shipped) -> Result<Vec<String>> {
        let records = self.records()?;
        let all = records.values().flat_map(|record| record.mods.values());
        let known: BTreeSet<&str> = all.map(|one| one.to.as_str()).collect();
        let mut others = names(&self.0.join("mods"));
        others.retain(|name| !known.contains(name.as_str()));
        for name in &others {
            let taken = names(&self.aside()).into_iter().collect();
            fs::create_dir_all(self.aside())?;
            let to = self.aside().join(free_name(name.clone(), "again", &taken));
            fs::rename(self.mod_folder(name), to)?;
        }
        others.retain(|name| !shipped.mods.contains(name));
        Ok(others)
    }

    /// Brings back what was put aside, unless its name is taken by now.
    pub fn bring_back(&self, shipped: &Shipped) -> Result<()> {
        for name in names(&self.aside()) {
            let from = self.aside().join(&name);
            let mut to = self.mod_folder(&name);
            if to.exists() && shipped.mods.contains(&name) {
                if disk::is_same(&from, &to)? {
                    disk::remove(&from)?;
                    continue;
                }
                // What Herdr does with one that somebody changed.
                let taken = names(&self.0.join("mods")).into_iter().collect();
                to = self.mod_folder(&free_name(format!("{name}-edited"), "again", &taken));
            }
            if !to.exists() {
                fs::create_dir_all(self.0.join("mods"))?;
                fs::rename(from, to)?;
            }
        }
        // Stays as long as something is in it.
        let _ = fs::remove_dir(self.aside());
        Ok(())
    }

    fn aside(&self) -> PathBuf {
        self.0.join("mods-stopped")
    }

    /// Takes out everything the entry added. The data its mods kept, in
    /// `data/<mod>`, is the person's and stays.
    pub fn remove(&self, id: &str) -> Result<Option<Record>> {
        let mut records = self.records()?;
        let Some(record) = records.shift_remove(id) else {
            return Ok(None);
        };
        keys::remove(&self.keys_file(), &record)?;
        for path in self.belongings(&record, &records) {
            disk::remove(&path)?;
        }
        for file in &record.assets {
            self.remove_empty_folders(file)?;
        }
        self.keep(&records)?;
        Ok(Some(record))
    }

    /// The files and folders that go with an entry, as far as no other needs them.
    fn belongings(&self, record: &Record, others: &Records) -> Vec<PathBuf> {
        let is_free = |is_used: &dyn Fn(&Record) -> bool| !others.values().any(is_used);
        let mut all = Vec::new();
        for name in record.layouts.values() {
            all.push(self.layout_file(name));
            all.push(self.0.join("layouts/.state").join(format!("{name}.json")));
        }
        for info in record.mods.values() {
            if is_free(&|other| other.mods.values().any(|other| other.to == info.to)) {
                all.push(self.mod_folder(&info.to));
            }
        }
        for name in record.themes.keys() {
            if is_free(&|other| other.themes.contains_key(name)) {
                all.push(self.theme_file(name));
            }
        }
        for file in &record.assets {
            if is_free(&|other| other.assets.contains(file)) {
                all.push(self.0.join(file));
            }
        }
        all
    }

    /// Says that everything of an entry is in. Until then a new start undoes it, so it is
    /// also what belongs to it outside of this folder that has to be there first.
    pub fn finish(&self, id: &str) -> Result<()> {
        let mut records = self.records()?;
        if let Some(record) = records.get_mut(id) {
            record.pending = false;
            self.keep(&records)?;
        }
        Ok(())
    }

    /// Takes the entry's keys out again and keeps the rest of it, for when Herdr
    /// refuses the whole file because of them.
    pub fn drop_keys(&self, id: &str) -> Result<()> {
        let mut records = self.records()?;
        if let Some(record) = records.get_mut(id) {
            keys::remove(&self.keys_file(), record)?;
            record.keys.clear();
            record.lent.clear();
            self.keep(&records)?;
        }
        Ok(())
    }

    /// The folder with what a mod saved, if it saved anything. An installation
    /// never touches it.
    pub fn data(&self, name: &str) -> Option<PathBuf> {
        let folder = self.0.join("data").join(name);
        (!files_in(&folder).is_empty()).then_some(folder)
    }

    /// The folders of an asset, as far as nothing else is in them.
    fn remove_empty_folders(&self, file: &str) -> Result<()> {
        let mut folder = Path::new(file).parent();
        while let Some(path) = folder.filter(|path| !path.as_os_str().is_empty()) {
            if fs::remove_dir(self.0.join(path)).is_err() {
                break;
            }
            folder = path.parent();
        }
        Ok(())
    }
}

/// The first free name: with the owner, then with a number.
fn free_name(name: String, owner: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(&name) {
        return name;
    }
    let owned = format!("{name}-{owner}");
    let mut free = owned.clone();
    let mut count = 0;
    while taken.contains(&free) {
        count += 1;
        free = format!("{owned}-{count}");
    }
    free
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
