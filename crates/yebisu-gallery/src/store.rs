//! Files of repositories by commit. A commit's name is the hash of its files, so
//! a folder here never changes and serves every entry that names it. Nothing in
//! it is ever run.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use crate::{
    Error, Result, disk,
    index::{is_commit, is_repository},
    place::Shelf,
    program::Program,
    tree,
};

/// Where public repositories are.
pub const GITHUB: &str = "https://github.com";

/// Of one repository, history folder included. The largest of the gallery have
/// 572 MB, and 11,044 files and folders.
const MOST: Weight = Weight {
    names: 100_000,
    bytes: 1 << 30,
};
/// What an empty file or a folder takes on a disk. Git can name millions of them
/// in a few kilobytes.
const NAME_BYTES: u64 = 4 << 10;
const FETCH_TIME: Duration = Duration::from_secs(10 * 60);
/// All repositories together, before old ones are dropped.
const ROOM: u64 = 4 << 30;

pub struct Store {
    root: PathBuf,
    /// The address before `/owner/repository`.
    address: String,
    /// Of one repository.
    most: Weight,
}

impl Store {
    pub fn new(root: PathBuf, address: &str) -> Self {
        Self {
            root,
            address: address.trim_end_matches('/').to_owned(),
            most: MOST,
        }
    }

    fn folder(&self, commit: &str) -> PathBuf {
        self.root.join(commit)
    }

    /// The files of a commit, if they are here.
    pub fn get(&self, commit: &str) -> Option<PathBuf> {
        let folder = self.folder(commit);
        (is_commit(commit) && folder.is_dir()).then_some(folder)
    }

    /// The files of a commit. Fetches this commit alone if they are not here.
    pub fn fetch(&self, repository: &str, commit: &str) -> Result<PathBuf> {
        if !is_repository(repository) || !is_commit(commit) {
            return Err(Error::Index("names a repository that cannot be"));
        }
        if let Some(folder) = self.get(commit) {
            // For `prune`: it was used just now.
            let _ = fs::File::open(&folder).and_then(|file| file.set_modified(SystemTime::now()));
            return Ok(folder);
        }
        fs::create_dir_all(&self.root)?;
        let fresh = disk::beside(&self.folder(&format!("incoming-{commit}")));
        let fetched = self
            .fetch_to(&fresh, repository, commit)
            .and_then(|()| Ok(fs::rename(&fresh, self.folder(commit))?));
        disk::remove(&fresh)?;
        // Another program may have been faster with the same commit.
        match self.get(commit) {
            Some(folder) => Ok(folder),
            None => fetched.map(|()| self.folder(commit)),
        }
    }

    fn fetch_to(&self, folder: &Path, repository: &str, commit: &str) -> Result<()> {
        fs::create_dir_all(folder)?;
        // Lines that git prints, which only `ls-tree` does.
        let counted = Arc::new(AtomicUsize::new(0));
        let too_large = || Error::TooLarge(repository.into());
        let watch = || {
            if counted.load(Ordering::Relaxed) > self.most.names {
                return Err(too_large());
            }
            if Weight::of(folder, self.most).is_above(self.most) {
                return Err(too_large());
            }
            Ok(())
        };
        let git = |args: &[&str]| {
            // Nothing of the person's settings: no login, no hooks, no filters.
            let plain = [
                "-c",
                "protocol.allow=never",
                "-c",
                "protocol.https.allow=always",
                "-c",
                if self.address.starts_with('/') {
                    "protocol.file.allow=always"
                } else {
                    "protocol.file.allow=never"
                },
                "-c",
                "credential.helper=",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.symlinks=true",
                "-c",
                "gc.auto=0",
                "-c",
                "http.lowSpeedLimit=1000",
                "-c",
                "http.lowSpeedTime=30",
            ];
            Program::new("git", FETCH_TIME)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .env("HOME", "/nonexistent")
                .folder(folder)
                .args(plain)
                .args(args)
                .count(&counted)
                .watch(&watch)
                .run()
        };
        let format = if commit.len() == 64 {
            "--object-format=sha256"
        } else {
            "--object-format=sha1"
        };
        git(&["init", "--quiet", "--template=", format, "."])?;
        let url = format!("{}/{repository}", self.address);
        let fetch = [
            "fetch",
            "--quiet",
            "--depth=1",
            "--no-tags",
            "--no-recurse-submodules",
            "--",
            &url,
            commit,
        ];
        git(&fetch)?;
        // `checkout` reads all names before it writes the first file, and a few
        // kilobytes can name more than there is memory for.
        git(&["ls-tree", "-r", "-t", "--name-only", commit, "--"])?;
        watch()?;
        counted.store(0, Ordering::Relaxed);
        git(&["checkout", "--quiet", "--detach", commit, "--"])?;
        if git(&["rev-parse", "HEAD"])?.trim() != commit {
            return Err(Error::Commit);
        }
        disk::remove(&folder.join(".git"))?;
        watch()?;
        tree::settle(folder)
    }

    /// Drops the commits that were not used for the longest time, until the rest
    /// has room. `kept` ones stay in any case.
    pub fn prune(&self, kept: &BTreeSet<String>) -> Result<()> {
        self.prune_to(kept, ROOM)
    }

    fn prune_to(&self, kept: &BTreeSet<String>, room: u64) -> Result<()> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Ok(());
        };
        let mut all: Vec<(SystemTime, String, u64)> = Vec::new();
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_commit(&name) {
                // Left over from a fetch that was cut short, if it is old enough.
                let age = SystemTime::now().duration_since(entry.metadata()?.modified()?);
                if age.is_ok_and(|age| age > FETCH_TIME * 2) {
                    disk::remove(&entry.path())?;
                }
                continue;
            }
            let used = entry.metadata()?.modified()?;
            all.push((used, name, Weight::of(&entry.path(), MOST).bytes));
        }
        all.sort();
        let mut total: u64 = all.iter().map(|(_, _, size)| size).sum();
        for (_, name, size) in all {
            if total <= room {
                break;
            }
            if !kept.contains(&name) {
                disk::remove(&self.folder(&name))?;
                total -= size;
            }
        }
        Ok(())
    }
}

/// What a folder takes.
#[derive(Clone, Copy, Debug, Default)]
struct Weight {
    names: usize,
    bytes: u64,
}

impl Weight {
    /// Ends where it is above `most`: it is too much then, and how much does not
    /// matter.
    fn of(folder: &Path, most: Self) -> Self {
        let mut weight = Self::default();
        let mut folders = vec![folder.to_owned()];
        while let Some(folder) = folders.pop() {
            // Git removes files of its own while it works.
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let about = entry.metadata().ok();
                let is_folder = about.as_ref().is_some_and(fs::Metadata::is_dir);
                weight.names += 1;
                weight.bytes += about.map_or(0, |about| about.len()).max(NAME_BYTES);
                if is_folder {
                    folders.push(entry.path());
                }
                if weight.is_above(most) {
                    return weight;
                }
            }
        }
        weight
    }

    fn is_above(self, most: Self) -> bool {
        self.names > most.names || self.bytes > most.bytes
    }
}

/// The repositories of one plan, by the commits the index names.
#[derive(Default)]
pub struct Checkouts(pub BTreeMap<String, PathBuf>);

impl Shelf for Checkouts {
    fn find(&self, repository: &str) -> Option<PathBuf> {
        self.0.get(repository).cloned()
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
