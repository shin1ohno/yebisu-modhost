//! The files of a folder in a repository nobody trusts. Everything that reads,
//! judges, hashes or copies a mod goes by this one list, so what the person
//! approves, what is compared and what is installed are always the same files.
//!
//! Links inside a repository are followed, because mods share files that way;
//! in their place stand the files they lead to. A link that leads anywhere else
//! is not there. The walk has a limit on everything it looks at, not only on
//! what it finds: a few links can make endless ways without a file at their end.

use std::{
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::{
    Error, Result,
    place::{
        files::{hash_file, hex, names},
        layout::SKIP,
        text,
    },
};

const MOST_DEPTH: usize = 64;

/// What is left of what one entry may take, over all its folders and however
/// often they are looked at. The largest repository of the gallery has 11,044
/// files and folders and 572 MB.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    entries: usize,
    bytes: u64,
    /// Of scripts, which are held in memory.
    text: u64,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            entries: 60_000,
            bytes: 1 << 30,
            text: 200 << 20,
        }
    }
}

impl Room {
    fn take_name(&mut self, folder: &Path) -> Result<()> {
        let left = self.entries.checked_sub(1);
        self.entries = left.ok_or_else(|| Error::TooLarge(folder.to_owned()))?;
        Ok(())
    }

    fn take_text(&mut self, path: &Path, bytes: u64) -> Result<()> {
        let left = self.text.checked_sub(bytes);
        self.text = left.ok_or_else(|| Error::TooLarge(path.to_owned()))?;
        self.take_bytes(path, bytes)
    }

    /// For what is about to be read.
    pub fn take_bytes(&mut self, path: &Path, bytes: u64) -> Result<()> {
        let left = self.bytes.checked_sub(bytes);
        self.bytes = left.ok_or_else(|| Error::TooLarge(path.to_owned()))?;
        Ok(())
    }
}

/// One file of a mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeFile {
    /// Its path below the folder, where an installation puts it.
    pub below: PathBuf,
    /// Where it is, by way of links.
    pub path: PathBuf,
    /// It, or a folder above it, is a link.
    pub is_linked: bool,
    pub bytes: u64,
}

impl TreeFile {
    /// A script of this folder itself. Those behind links are often those of
    /// another mod, so they say nothing about where this one belongs.
    fn is_own_script(&self) -> bool {
        let end = self.below.extension().and_then(|end| end.to_str());
        !self.is_linked && end.is_some_and(|end| ["js", "mjs"].contains(&end))
    }
}

/// Files before folders, each by name.
#[derive(Clone, Debug, Default)]
pub struct Tree(Vec<TreeFile>);

impl Tree {
    /// Lists the files and reads none. Nothing is in a folder that lies outside
    /// the repository.
    pub fn list(folder: &Path, repository: &Path, room: &mut Room) -> Result<Self> {
        let mut tree = Self::default();
        let Some(top) = real(repository) else {
            return Ok(tree);
        };
        if real(folder).is_some_and(|folder| is_inside(&folder, &top)) {
            tree.add(folder, Path::new(""), &top, room, (0, false))?;
        }
        Ok(tree)
    }

    fn add(
        &mut self,
        from: &Path,
        below: &Path,
        top: &Path,
        room: &mut Room,
        (depth, is_linked): (usize, bool),
    ) -> Result<()> {
        if depth > MOST_DEPTH {
            return Err(Error::TooLarge(from.to_owned()));
        }
        let mut folders = Vec::new();
        for name in names(from) {
            let path = from.join(&name);
            room.take_name(from)?;
            if SKIP.contains(&name.as_str()) || leads_away(&path, top) {
                continue;
            }
            let about = fs::metadata(&path)?;
            let below = below.join(&name);
            let is_linked = is_linked || path.is_symlink();
            if about.is_dir() {
                folders.push((path, below, is_linked));
            } else if about.is_file() {
                self.0.push(TreeFile {
                    below,
                    path,
                    is_linked,
                    bytes: about.len(),
                });
            }
        }
        for (path, below, is_linked) in folders {
            self.add(&path, &below, top, room, (depth + 1, is_linked))?;
        }
        Ok(())
    }

    pub fn files(&self) -> &[TreeFile] {
        &self.0
    }

    /// For an entry that brings these files: they are hashed and copied.
    pub fn take_room(&self, folder: &Path, room: &mut Room) -> Result<()> {
        room.take_bytes(folder, self.0.iter().map(|file| file.bytes).sum())
    }

    /// The same for two folders if an installation would copy the same files.
    pub fn hash(&self) -> Result<String> {
        let mut hash = Sha256::new();
        for file in &self.0 {
            let mut own = Sha256::new();
            hash_file(&file.path, &mut own)?;
            let name = file.below.as_os_str().as_encoded_bytes();
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name);
            hash.update(own.finalize());
        }
        Ok(hex(&hash.finalize()))
    }

    /// All own scripts of a mod, one after the other.
    pub fn scripts(&self, folder: &Path, room: &mut Room) -> Result<String> {
        let scripts = self.0.iter().filter(|file| file.is_own_script());
        room.take_text(folder, scripts.clone().map(|file| file.bytes).sum())?;
        let texts: Vec<String> = scripts.filter_map(|file| text::read(&file.path)).collect();
        Ok(texts.join("\n"))
    }

    /// Copies the files. What links lead to is copied in their place.
    pub fn copy(&self, to: &Path) -> Result<()> {
        fs::create_dir_all(to)?;
        for file in &self.0 {
            let to = to.join(&file.below);
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::copy(&file.path, to)?;
        }
        Ok(())
    }
}

fn real(path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok()
}

/// Both without links. The history is no part of a repository's files.
fn is_inside(path: &Path, top: &Path) -> bool {
    path.strip_prefix(top)
        .is_ok_and(|below| !below.iter().any(|part| part == ".git"))
}

/// Whether a link leads out of its repository, to nowhere, or back to a folder
/// it lies in.
fn leads_away(path: &Path, top: &Path) -> bool {
    if !path.is_symlink() {
        return false;
    }
    let (Some(to), Some(folder)) = (real(path), path.parent().and_then(real)) else {
        return true;
    };
    to == top || !is_inside(&to, top) || folder.starts_with(&to)
}

/// Takes the links that lead out of a repository, or to nowhere, out of its
/// files, so that no reader of any kind is led to the person's own.
pub(crate) fn settle(repository: &Path) -> Result<()> {
    let top = fs::canonicalize(repository)?;
    let mut folders = vec![top.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_symlink()
                && !real(&entry.path()).is_some_and(|to| is_inside(&to, &top))
            {
                fs::remove_file(entry.path())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
