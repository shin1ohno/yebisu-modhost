//! What an entry needs beside its own files: packages, a build, its own install
//! script, files in the home folder, a hook in an agent's settings. Found by reading
//! alone. The person sees every command and every file before approving, and the
//! approval names them; `yebisu-serve` runs them once then.
//!
//! [`told`] reads the commands of the documents, [`by_hand`] what they leave to the
//! owner's hands, [`programs`] what the code starts and its repository can build, and
//! [`order`] makes the steps of all that.
//!
//! No command touches the person's home folder. Each entry has a folder of its own, in
//! which its commands run with `HOME` leading to a folder there, so that what they
//! install for the user lies beside it. What has to lie in the person's home is a step
//! of its own, [`Work::Copy`] or [`Work::Setting`], or is found there after a script
//! ran; `yebisu-serve` puts it in its place and takes it back.

pub mod by_hand;
pub(crate) mod order;
pub(crate) mod people;
pub(crate) mod programs;
pub mod settings;
pub(crate) mod told;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub use settings::{Agent, Setting};

use crate::place::{Plan, files::hex, text};

/// Where something is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// In the entry's own copy of its repository.
    Repository(String),
    /// In the same copy of another repository that one of its mods comes from.
    Other(String, String),
    /// In a mod, by its name in the entry.
    Mod(String, String),
    /// In Herdr's folder.
    App(String),
    /// In the person's home folder.
    Home(String),
}

impl Place {
    /// For the person.
    pub fn shown(&self) -> String {
        match self {
            Self::Repository(path) if path.is_empty() => "its repository".to_owned(),
            Self::Repository(path) => path.clone(),
            Self::Other(repository, path) => format!("{repository}/{path}"),
            Self::Mod(name, path) => format!("mods/{name}/{path}"),
            Self::App(path) => format!("Herdr's folder/{path}"),
            Self::Home(path) => format!("~/{path}"),
        }
    }
}

/// What a step does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    /// Runs this text with `bash`.
    Run {
        script: String,
        folder: Place,
        /// Seconds.
        time: u64,
        /// It is needless on a host that has one of these programs.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        provides: Vec<String>,
    },
    /// Puts a file or a folder somewhere.
    Copy { from: Place, to: Place },
    /// Adds to an agent's settings.
    Setting(Setting),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub title: String,
    /// Why it is needed, and what reading a script tells that it does.
    pub why: String,
    pub work: Work,
}

/// Everything an entry needs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub steps: Vec<Step>,
    /// What only the person can do, in the words of the documents: an account, a key,
    /// a choice.
    pub yours: Vec<String>,
    /// Files that its mods import and that one of the steps has to make.
    pub lacks: BTreeMap<String, Vec<String>>,
    /// Commands of the documents that are no step, each with the reason.
    pub left_out: Vec<String>,
}

impl Setup {
    /// Changes when a step does.
    pub fn hash(&self) -> String {
        let steps = serde_json::to_string(&self.steps).unwrap_or_default();
        hex(&Sha256::digest(steps))
    }

    pub fn has_commands(&self) -> bool {
        let mut steps = self.steps.iter();
        steps.any(|step| matches!(step.work, Work::Run { .. }))
    }
}

/// What is looked at.
pub struct Entry<'a> {
    pub root: &'a Path,
    /// The entry's folder below it.
    pub path: String,
    pub base: PathBuf,
    /// `owner/repository`, in small letters.
    pub repository: String,
    pub plan: &'a Plan,
    /// The folders of its own mods by their names.
    pub own: BTreeMap<String, PathBuf>,
    /// Of other repositories.
    pub guests: BTreeMap<String, PathBuf>,
    /// Every file of the repository.
    pub files: BTreeSet<String>,
}

/// Reads what an entry needs. `root` has the files of its repository.
///
/// It does not depend on what the host has, or an approval would end when the person
/// installs a program.
pub fn find(plan: &Plan, root: &Path, repository: &str) -> Setup {
    let (mut own, mut guests) = (BTreeMap::new(), BTreeMap::new());
    for (name, folder) in &plan.mods {
        if folder.copy_of.is_some() {
            continue;
        }
        let group = match folder.repository {
            Some(_) => &mut guests,
            None => &mut own,
        };
        group.insert(name.clone(), folder.folder.clone());
    }
    let entry = Entry {
        root,
        path: crate::place::files::below(&plan.base, root),
        base: plan.base.clone(),
        repository: repository.to_lowercase(),
        plan,
        own,
        guests,
        files: programs::files_of(root),
    };
    order::setup(&entry)
}

/// A name in single quotes for a shell.
pub fn quoted(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-/:@%+=,~".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// A document that may be long.
fn read_doc(path: &Path) -> String {
    text::read_doc(path).unwrap_or_default()
}

/// A value as JSON keeps it, for what is compared.
fn same(one: &Value, other: &Value) -> bool {
    one == other
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
