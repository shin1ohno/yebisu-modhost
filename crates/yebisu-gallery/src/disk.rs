//! Writing files so that a crash leaves either the old or the new one.

use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::{Result, place::files::hash_file};

static COUNT: AtomicU64 = AtomicU64::new(0);

/// A name beside `path` that nobody else uses.
pub fn beside(path: &Path) -> PathBuf {
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".new-{}-{count}", std::process::id()));
    path.with_file_name(name)
}

/// Writes the whole file in one step. One that is there keeps who may read it.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let fresh = beside(path);
    let before = fs::metadata(path).ok().map(|about| about.permissions());
    let written = File::create_new(&fresh).and_then(|mut file| {
        if let Some(before) = before {
            file.set_permissions(before)?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&fresh, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    Ok(written?)
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    write(path, text.as_bytes())
}

/// The value in a file, or the default if there is no file yet. A file that is
/// there and cannot be read is an error, so that nothing overwrites it.
pub fn read_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error.into()),
    }
}

/// More than any text of the gallery has.
const MOST_TEXT: u64 = 64 << 20;

/// The bytes of a file nobody trusts: nothing if it is no plain file, such as a
/// device behind a link that never ends, or too large.
pub fn read_untrusted(path: &Path) -> Option<Vec<u8>> {
    let is_fine = |about: &fs::Metadata| about.len() <= MOST_TEXT;
    fs::metadata(path).ok().filter(is_fine)?;
    read_start(path, MOST_TEXT)
}

/// The same for the first bytes of a file, whatever its length.
pub fn read_start(path: &Path, most: u64) -> Option<Vec<u8>> {
    // Asked first, because opening a pipe can wait for ever.
    fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let file = File::open(path).ok()?;
    file.metadata().ok().filter(fs::Metadata::is_file)?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Removes a file or a folder with everything in it; nothing there is fine. Folders
/// that nobody may write to, as Go keeps what it downloaded, are opened for it.
pub fn remove(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(about) if about.is_dir() => match fs::remove_dir_all(path) {
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                open_up(path)?;
                fs::remove_dir_all(path)
            }
            other => other,
        },
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

/// Lets the owner change a folder and those below it. Links are not followed.
fn open_up(folder: &Path) -> Result<()> {
    let mode = fs::symlink_metadata(folder)?.permissions().mode();
    if mode & 0o700 != 0o700 {
        fs::set_permissions(folder, fs::Permissions::from_mode(mode | 0o700))?;
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            open_up(&entry.path())?;
        }
    }
    Ok(())
}

/// Copies a folder with everything in it, links as links.
pub fn copy_all(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (kind, path) = (entry.file_type()?, entry.path());
        let to = to.join(entry.file_name());
        if kind.is_dir() {
            copy_all(&path, &to)?;
        } else if kind.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(&path)?, to)?;
        } else if kind.is_file() {
            fs::copy(path, to)?;
        }
    }
    Ok(())
}

/// Whether two files, or two folders with everything in them, are the same. A link
/// in a folder is never the same as anything.
pub fn is_same(one: &Path, other: &Path) -> Result<bool> {
    let (one, other) = (&fs::canonicalize(one)?, &fs::canonicalize(other)?);
    let all = |top: &Path| -> Result<Vec<(PathBuf, u64)>> {
        let mut all = Vec::new();
        let mut open = vec![top.to_owned()];
        while let Some(path) = open.pop() {
            let about = fs::symlink_metadata(&path)?;
            if about.is_dir() {
                for entry in fs::read_dir(&path)? {
                    open.push(entry?.path());
                }
            }
            // No file has this length.
            let length = if about.is_file() {
                about.len()
            } else {
                u64::MAX
            };
            let below = path.strip_prefix(top).unwrap_or(&path).to_owned();
            if about.is_symlink() {
                all.push((path, length));
            } else {
                all.push((below, length));
            }
        }
        all.sort();
        Ok(all)
    };
    let (files, others) = (all(one)?, all(other)?);
    if files != others {
        return Ok(false);
    }
    let hash = |path: &Path| -> Result<_> {
        let mut hash = Sha256::new();
        hash_file(path, &mut hash)?;
        Ok(hash.finalize())
    };
    for (below, length) in files {
        let at = |top: &Path| match below.as_os_str().is_empty() {
            true => top.to_owned(),
            false => top.join(&below),
        };
        if length != u64::MAX && hash(&at(one))? != hash(&at(other))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The files of a folder of our own with their paths. Links are left out.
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
