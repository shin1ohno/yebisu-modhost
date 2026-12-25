//! Files of repositories by commit. A commit's name is the hash of its files, so
//! a folder here never changes and serves every entry that names it. Nothing in
//! it is ever run.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::{
    Error, Result, disk,
    index::{is_commit, is_repository},
    install::files_in,
    place::Shelf,
    program::Program,
};

/// Where public repositories are.
pub const GITHUB: &str = "https://github.com";

/// Of one repository, history folder included. The largest of the gallery has
/// 300 MB of files.
const MOST_BYTES: u64 = 1 << 30;
const FETCH_TIME: Duration = Duration::from_secs(10 * 60);
/// All repositories together, before old ones are dropped.
const ROOM: u64 = 4 << 30;

pub struct Store {
    root: PathBuf,
    /// The address before `/owner/repository`.
    address: String,
}

impl Store {
    pub fn new(root: PathBuf, address: &str) -> Self {
        Self {
            root,
            address: address.trim_end_matches('/').to_owned(),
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
        let watch = || {
            if size_of(folder) > MOST_BYTES {
                return Err(Error::TooLarge(repository.into()));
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
        git(&["checkout", "--quiet", "--detach", commit, "--"])?;
        if git(&["rev-parse", "HEAD"])?.trim() != commit {
            return Err(Error::Commit);
        }
        disk::remove(&folder.join(".git"))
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
            all.push((used, name, size_of(&entry.path())));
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

fn size_of(folder: &Path) -> u64 {
    files_in(folder)
        .iter()
        .filter_map(|file| Some(fs::symlink_metadata(file).ok()?.len()))
        .sum()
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
