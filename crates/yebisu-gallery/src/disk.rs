//! Writing files so that a crash leaves either the old or the new one.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use serde::{Serialize, de::DeserializeOwned};

use crate::Result;

static COUNT: AtomicU64 = AtomicU64::new(0);

/// A name beside `path` that nobody else uses.
pub fn beside(path: &Path) -> PathBuf {
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".new-{}-{count}", std::process::id()));
    path.with_file_name(name)
}

/// Writes the whole file in one step.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let fresh = beside(path);
    let written = File::create_new(&fresh).and_then(|mut file| {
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
    let is_fine = |about: &fs::Metadata| about.is_file() && about.len() <= MOST_TEXT;
    // Asked first, because opening a pipe can wait for ever.
    fs::metadata(path).ok().filter(is_fine)?;
    let file = File::open(path).ok()?;
    file.metadata().ok().filter(is_fine)?;
    let mut bytes = Vec::new();
    file.take(MOST_TEXT).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// Removes a file or a folder with everything in it; nothing there is fine.
pub fn remove(path: &Path) -> Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(about) if about.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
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
