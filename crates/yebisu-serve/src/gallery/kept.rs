//! What an entry leaves behind for the person when it goes: a copy of each file of theirs
//! that could not be put back, and the script with their status line where they built that
//! into something of their own. Notes name these places, so nothing here ever deletes or
//! changes them again. They lie in the entry's folder and outlive everything else in it.

use std::{
    fs,
    path::{Path, PathBuf},
};

use yebisu_gallery::remove;

use super::made::is_same_file;
use crate::Result;

/// The folder with the copies, in the one of the entry.
const KEPT: &str = "kept";
/// How the scripts are called that run two status lines. Each new one that the person
/// keeps has a number of its own.
const BOTH: &str = "both-status-lines";

/// The places for a script with two status lines, the best first.
pub(super) fn scripts(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let names = (1..).map(|count| match count {
        1 => format!("{BOTH}.sh"),
        count => format!("{BOTH}-{count}.sh"),
    });
    names.map(|name| folder.join(name))
}

/// Whether a command runs such a script of the entry with this folder.
pub(super) fn runs_script(command: &str, folder: &Path) -> bool {
    command.contains(&*folder.join(BOTH).to_string_lossy())
}

/// Keeps a copy of a person's file for good. `name` is that of their file. The same bytes
/// are kept once.
pub(super) fn keep(folder: &Path, name: &str, copy: &Path) -> Result<PathBuf> {
    let kept = folder.join(KEPT);
    fs::create_dir_all(&kept)?;
    let mut all = (1..).map(|count| kept.join(format!("{name}.{count}")));
    let to = all.find(|to| to.symlink_metadata().is_err() || is_same_file(to, copy));
    let to = to.unwrap_or_default();
    // A second name needs no room on the disk, so a full one loses nothing.
    if !to.exists() && fs::hard_link(copy, &to).is_err() {
        yebisu_gallery::write(&to, &fs::read(copy)?)?;
    }
    Ok(to)
}

/// Keeps a whole folder of copies. Returns where it lies from then on.
pub(super) fn keep_all(folder: &Path, copies: &Path) -> Result<PathBuf> {
    let kept = folder.join(KEPT);
    fs::create_dir_all(&kept)?;
    fs::create_dir_all(copies)?;
    let mut all = (1..).map(|count| kept.join(format!("all-{count}")));
    let to = all.find(|to| to.symlink_metadata().is_err());
    let to = to.unwrap_or_default();
    fs::rename(copies, &to)?;
    Ok(to)
}

/// Deletes what is in the folder of an entry, but for what is kept and for `more`, and the
/// folder too if nothing is left.
pub(super) fn clear(folder: &Path, more: &[&str]) -> Result<()> {
    let Ok(all) = fs::read_dir(folder) else {
        return Ok(());
    };
    for one in all {
        let one = one?;
        let name = one.file_name();
        let name = name.to_string_lossy();
        if name != KEPT && !name.starts_with(BOTH) && !more.contains(&&*name) {
            remove(&one.path())?;
        }
    }
    // It stays as long as something is in it.
    let _ = fs::remove_dir(folder);
    Ok(())
}

/// Where the copies are, if there are any.
pub(super) fn copies(folder: &Path) -> Option<PathBuf> {
    let kept = folder.join(KEPT);
    let is_any = fs::read_dir(&kept).is_ok_and(|mut all| all.next().is_some());
    is_any.then_some(kept)
}

/// What became of a file of the person that is not as it was before the entry came.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum How {
    /// Somebody changed it since, in a way that hides what the entry did.
    Changed,
    /// Somebody took it away.
    Gone,
    Failed(String),
    /// The status line in it is another one, which may run this script.
    Line(PathBuf),
}

/// Such a file, and where what it was before lies from now on, if it was there.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stayed {
    pub path: PathBuf,
    pub how: How,
    pub kept: Option<PathBuf>,
}

impl Stayed {
    /// For the person. `is_new` says whether another version wrote the file again since.
    pub fn told(&self, is_new: bool) -> Option<String> {
        let path = self.path.display();
        let kept = self.kept.as_ref().map(|kept| kept.display());
        let what = match &self.how {
            How::Line(script) => {
                return Some(format!(
                    "The status line in {path} is not the one that the entry wrote there, and may \
                     run {}. That runs the one that you had before, so it stays.",
                    script.display()
                ));
            }
            _ if is_new => {
                return Some(format!(
                    "What {path} was before the entry came is in {}.",
                    kept?
                ));
            }
            How::Changed => format!("{path} was changed since and stays as it is."),
            How::Gone => format!("{path} is not there any more."),
            How::Failed(why) => format!("{path} could not be put back as it was: {why}."),
        };
        let kept = kept.map(|kept| format!(" What it was before is in {kept}."));
        Some(what + &kept.unwrap_or_default())
    }
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;
