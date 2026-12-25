//! Copying a mod folder out of a repository nobody trusts.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Error, Result,
    place::{files::names, layout::SKIP},
};

/// More than any mod needs.
const MOST_FILES: usize = 20_000;
const MOST_BYTES: u64 = 1 << 30;
const MOST_DEPTH: usize = 64;

/// Whether a link leads out of its repository, to nowhere, or back to a folder
/// it lies in. Links between a repository's own files are followed instead: mods
/// share files that way.
pub fn leads_out(path: &Path, repository: &Path) -> bool {
    if !path.is_symlink() {
        return false;
    }
    let real = |path: &Path| fs::canonicalize(path).ok();
    let folder = path.parent().and_then(real);
    let (Some(to), Some(top), Some(folder)) = (real(path), real(repository), folder) else {
        return true;
    };
    let is_history = to.components().any(|part| part.as_os_str() == ".git");
    to == top || !to.starts_with(&top) || is_history || folder.starts_with(&to)
}

/// Walks over the files of a folder in a fixed order, those that links lead to
/// in the place of the links.
struct Visitor<'a> {
    repository: &'a Path,
    visit: &'a mut dyn FnMut(&Path, &Path) -> Result<()>,
    files: usize,
    bytes: u64,
}

impl Visitor<'_> {
    fn folder(&mut self, from: &Path, below: &Path, depth: usize) -> Result<()> {
        if depth > MOST_DEPTH {
            return Err(Error::TooLarge(from.to_owned()));
        }
        for name in names(from) {
            let path = from.join(&name);
            if SKIP.contains(&name.as_str()) || leads_out(&path, self.repository) {
                continue;
            }
            let about = fs::metadata(&path)?;
            let below = below.join(&name);
            if about.is_dir() {
                self.folder(&path, &below, depth + 1)?;
            } else if about.is_file() {
                self.files += 1;
                self.bytes += about.len();
                if self.files > MOST_FILES || self.bytes > MOST_BYTES {
                    return Err(Error::TooLarge(from.to_owned()));
                }
                (self.visit)(&below, &path)?;
            }
        }
        Ok(())
    }
}

/// Calls `visit` with the path below the folder and the file itself, for every
/// file that an installation copies.
pub fn each_file(
    folder: &Path,
    repository: &Path,
    visit: &mut dyn FnMut(&Path, &Path) -> Result<()>,
) -> Result<()> {
    let mut visitor = Visitor {
        repository,
        visit,
        files: 0,
        bytes: 0,
    };
    visitor.folder(folder, Path::new(""), 0)
}

/// Copies a folder. What links lead to is copied in their place.
pub fn copy_folder(from: &Path, to: &Path, repository: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    each_file(from, repository, &mut |below, file| {
        let to = to.join(below);
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::copy(file, to)?;
        Ok(())
    })
}

/// The files of a folder with their paths below it. Links are left out.
pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    let all = crate::place::files::walk(folder, &|_, _| true);
    all.into_iter()
        .flat_map(|part| {
            let path = part.path;
            part.files.into_iter().map(move |name| path.join(name))
        })
        .filter(|path| !path.is_symlink() && path.is_file())
        .collect()
}
