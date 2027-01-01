//! What an entry put into the person's home folder and Herdr's beside its mods, so
//! that exactly that can go again. It is written down before anything changes, and a
//! file that was there is kept whole.

use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, ser::PrettyFormatter};
use sha2::{Digest, Sha256};
use yebisu_gallery::setup::settings::{self, Added, Kind};

use super::difference::difference;
use crate::Result;

/// The longest file of the person that is changed.
const MOST_BYTES: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    /// A folder that was made.
    Folder(PathBuf),
    /// A link, and where it leads.
    Link(PathBuf, PathBuf),
    /// A file, by the hash it got, and the copy of what was there.
    File(PathBuf, String, Option<PathBuf>),
    /// Something in an agent's settings, and the copy of the file as it was.
    Setting(PathBuf, Kind, Added, Option<PathBuf>),
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept(Vec<Change>);

/// What one entry changed. `folder` is the entry's own.
pub struct Journal {
    folder: PathBuf,
    kept: Kept,
}

fn hash(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A file of the person as it is now: nothing if there is none, an error if it is
/// something else than a plain file of a sensible length.
pub fn there(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match fs::metadata(path) {
        Ok(about) if about.is_file() && about.len() <= MOST_BYTES => Ok(Some(fs::read(path)?)),
        Ok(_) => Err(std::io::Error::other("is no file that can be changed")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// JSON with the indentation that the file had.
pub fn written(all: &Map<String, Value>, like: &str) -> Result<String> {
    let indent = like.lines().find_map(|line| {
        let length = line.len() - line.trim_start().len();
        (length > 0).then(|| line[..length].to_owned())
    });
    let indent = indent.unwrap_or_else(|| "  ".to_owned());
    let mut out = Vec::new();
    let format = PrettyFormatter::with_indent(indent.as_bytes());
    all.serialize(&mut serde_json::Serializer::with_formatter(
        &mut out, format,
    ))?;
    let end = if like.is_empty() || like.ends_with('\n') {
        "\n"
    } else {
        ""
    };
    Ok(String::from_utf8_lossy(&out).into_owned() + end)
}

/// Settings with something more in them.
pub struct Settled {
    pub old: Option<String>,
    pub new: String,
    added: Added,
}

/// What an agent's settings would be. Nothing if they have it already, an error if
/// they cannot be read, so that nothing overwrites them.
pub fn settled(path: &Path, kind: Kind, value: &Value, both: &Path) -> Result<Option<Settled>> {
    let old = there(path)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let mut all: Map<String, Value> = match &old {
        Some(text) if !text.trim().is_empty() => serde_json::from_str(text)?,
        _ => Map::new(),
    };
    let Some(added) = settings::add(&mut all, kind, value, &both.to_string_lossy()) else {
        return Ok(None);
    };
    let new = written(&all, old.as_deref().unwrap_or_default())?;
    Ok(Some(Settled { old, new, added }))
}

impl Settled {
    pub fn difference(&self) -> String {
        difference(self.old.as_deref().unwrap_or_default(), &self.new)
    }
}

impl Journal {
    pub fn open(folder: &Path) -> Result<Self> {
        Ok(Self {
            kept: yebisu_gallery::read_json(&folder.join("journal.json"))?,
            folder: folder.to_owned(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.kept.0.is_empty()
    }

    fn keep(&mut self, change: Change) -> Result<()> {
        self.kept.0.push(change);
        self.save()
    }

    fn save(&self) -> Result<()> {
        let path = self.folder.join("journal.json");
        if self.kept.0.is_empty() {
            return Ok(yebisu_gallery::remove(&path)?);
        }
        Ok(yebisu_gallery::write_json(&path, &self.kept)?)
    }

    /// Makes the folders above a file, from the top down.
    fn make_room(&mut self, path: &Path) -> Result<()> {
        let missing: Vec<PathBuf> = path
            .ancestors()
            .skip(1)
            .take_while(|folder| !folder.exists())
            .map(Path::to_owned)
            .collect();
        for folder in missing.into_iter().rev() {
            self.keep(Change::Folder(folder.clone()))?;
            fs::create_dir(folder)?;
        }
        Ok(())
    }

    /// A copy of what is there now.
    fn backup(&self, path: &Path) -> Result<Option<PathBuf>> {
        let Some(bytes) = there(path)? else {
            return Ok(None);
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let to = (1..)
            .map(|count| self.folder.join("backup").join(format!("{name}.{count}")))
            .find(|to| !to.exists());
        let to = to.unwrap_or_default();
        yebisu_gallery::write(&to, &bytes)?;
        Ok(Some(to))
    }

    /// A link where nothing is. Says whether it came in.
    pub fn link(&mut self, at: &Path, to: &Path) -> Result<bool> {
        if at.symlink_metadata().is_ok() {
            return Ok(false);
        }
        self.make_room(at)?;
        self.keep(Change::Link(at.to_owned(), to.to_owned()))?;
        symlink(to, at)?;
        Ok(true)
    }

    /// Writes a file, whatever was there. Says whether anything changed.
    pub fn put(&mut self, path: &Path, from: &Path) -> Result<bool> {
        let bytes = fs::read(from)?;
        if there(path)?.is_some_and(|old| old == bytes) {
            return Ok(false);
        }
        self.make_room(path)?;
        let backup = self.backup(path)?;
        self.keep(Change::File(path.to_owned(), hash(&bytes), backup))?;
        // Where a link leads, the person's file stays one.
        let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let is_new = !real.exists();
        yebisu_gallery::write(&real, &bytes)?;
        if is_new {
            fs::set_permissions(&real, fs::metadata(from)?.permissions())?;
        }
        Ok(true)
    }

    pub fn settle(&mut self, path: &Path, kind: Kind, value: &Value) -> Result<bool> {
        let both = self.folder.join("both-status-lines.sh");
        let Some(settled) = settled(path, kind, value, &both)? else {
            return Ok(false);
        };
        self.make_room(path)?;
        let backup = self.backup(path)?;
        let added = settled.added.clone();
        if let Some(script) = &added.both {
            yebisu_gallery::write(&both, script.as_bytes())?;
        }
        self.keep(Change::Setting(path.to_owned(), kind, added, backup))?;
        let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        yebisu_gallery::write(&real, settled.new.as_bytes())?;
        Ok(true)
    }

    /// Takes everything out again, the last first. Returns what the person should
    /// know: a file that somebody changed since stays as it is.
    pub fn undo(&mut self) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        while let Some(change) = self.kept.0.last().cloned() {
            if let Err(error) = undo(&change, &mut notes) {
                notes.push(format!("Something could not be taken back: {error}"));
            }
            self.kept.0.pop();
            self.save()?;
        }
        yebisu_gallery::remove(&self.folder.join("both-status-lines.sh"))?;
        Ok(notes)
    }
}

fn restore(path: &Path, backup: Option<&PathBuf>) -> Result<()> {
    match backup {
        Some(backup) => {
            let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
            yebisu_gallery::write(&real, &fs::read(backup)?)?;
        }
        None => yebisu_gallery::remove(path)?,
    }
    Ok(())
}

fn undo(change: &Change, notes: &mut Vec<String>) -> Result<()> {
    match change {
        // Only while it is empty.
        Change::Folder(path) => {
            let _ = fs::remove_dir(path);
        }
        Change::Link(at, to) => {
            if fs::read_link(at).is_ok_and(|now| now == *to) {
                fs::remove_file(at)?;
            }
        }
        Change::File(path, hash_then, backup) => {
            let now = there(path)?;
            if now.as_ref().is_some_and(|now| hash(now) == *hash_then) {
                restore(path, backup.as_ref())?;
            } else if now.is_some() {
                let kept = backup
                    .as_ref()
                    .map(|backup| format!(" What it was before is in {}.", backup.display()));
                notes.push(format!(
                    "{} was changed since and stays as it is.{}",
                    path.display(),
                    kept.unwrap_or_default()
                ));
            }
        }
        Change::Setting(path, kind, added, backup) => {
            let Some(bytes) = there(path)? else {
                return Ok(());
            };
            let text = String::from_utf8_lossy(&bytes);
            let mut all: Map<String, Value> = serde_json::from_str(&text)?;
            settings::take_out(&mut all, *kind, added);
            let before = backup.as_ref().map(fs::read).transpose()?;
            let was = match &before {
                Some(bytes) if !bytes.trim_ascii().is_empty() => serde_json::from_slice(bytes)?,
                _ => Map::new(),
            };
            if all == was {
                // As it was, to the last space.
                restore(path, backup.as_ref())?;
            } else {
                let real = path.canonicalize().unwrap_or_else(|_| path.clone());
                yebisu_gallery::write(&real, written(&all, &text)?.as_bytes())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
