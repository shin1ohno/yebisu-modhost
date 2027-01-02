//! What the person decided: which content may run, what is installed, and
//! whether anything of the gallery runs at all. One file, always whole.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};

use crate::{Result, disk, index::Listed, install::Names, place::Kind};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The stop switch for everything.
    pub stopped: bool,
    /// The hash of the content that may run, by entry.
    pub approved: BTreeMap<String, String>,
    pub installed: BTreeMap<String, Installed>,
    /// The changes to files of the person that were shown and may be made, by entry.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub changes: BTreeMap<String, BTreeSet<String>>,
}

/// An installed entry, with enough to install it again without the index.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installed {
    /// Of the content that is installed.
    pub hash: String,
    /// The entry's own stop switch.
    pub stopped: bool,
    pub is_layout: bool,
    pub repository: String,
    pub commit: String,
    pub path: String,
    pub name: String,
    pub blurb: String,
    pub stars: u32,
    pub layout_files: Vec<String>,
    /// The commits of other repositories that parts of it come from.
    pub others: BTreeMap<String, String>,
    /// The names that its mods got, which it keeps while it is stopped.
    #[serde(skip_serializing_if = "Names::is_empty")]
    pub mods: Names,
    /// Why it does not run although nobody stopped it, in words for the person.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub trouble: String,
}

impl Installed {
    pub fn new(entry: &Listed, hash: String, others: BTreeMap<String, String>) -> Self {
        Self {
            hash,
            stopped: false,
            is_layout: entry.kind == Kind::Layout,
            repository: entry.repository.clone(),
            commit: entry.commit.clone(),
            path: entry.path.clone(),
            name: entry.name.clone(),
            blurb: entry.blurb.clone(),
            stars: entry.stars,
            layout_files: entry.layout_files.clone(),
            others,
            mods: Names::new(),
            trouble: String::new(),
        }
    }

    pub fn listed(&self, key: &str) -> Listed {
        Listed {
            key: key.to_owned(),
            kind: if self.is_layout {
                Kind::Layout
            } else {
                Kind::Mod
            },
            repository: self.repository.clone(),
            commit: self.commit.clone(),
            path: self.path.clone(),
            name: self.name.clone(),
            blurb: self.blurb.clone(),
            stars: self.stars,
            pushed: String::new(),
            layout_files: self.layout_files.clone(),
            mod_names: Vec::new(),
            picture: None,
        }
    }
}

/// The file the state is kept in.
pub struct StateFile(PathBuf);

impl StateFile {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn read(&self) -> Result<State> {
        disk::read_json(&self.0)
    }

    /// Changes the state in one step.
    pub fn change(&self, change: impl FnOnce(&mut State)) -> Result<State> {
        let mut state = self.read()?;
        change(&mut state);
        disk::write_json(&self.0, &state)?;
        Ok(state)
    }
}
