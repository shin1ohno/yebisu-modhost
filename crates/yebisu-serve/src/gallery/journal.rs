//! What an entry put into the person's home folder and Herdr's beside its mods, so
//! that exactly that can go again. It is written down before anything changes, and a
//! file that was there is kept whole.
//!
//! Several entries can change one file, and ask for one link. So each journal looks at
//! those of the others beside it: [`layers`](super::layers) takes one change out of the
//! middle.

use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, ser::PrettyFormatter};
use sha2::{Digest, Sha256};
use yebisu_gallery::setup::settings::{self, Added, Kind};

use super::layers::{Layer, What};
use crate::{Error, Result};

/// The longest file of the person that is changed.
pub const MOST_BYTES: u64 = 4 << 20;
const FILE: &str = "journal.json";
/// Runs the person's status line and the entry's. In the entry's folder.
pub(super) const BOTH: &str = "both-status-lines.sh";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Change {
    /// A folder that was made.
    Folder(PathBuf),
    /// A link, and where it leads. It waits while the link of another entry is there.
    Link(PathBuf, PathBuf),
    /// A file that came or changed.
    File(Box<Layer>),
}

impl Change {
    fn path(&self) -> &Path {
        match self {
            Self::Folder(path) | Self::Link(path, _) => path,
            Self::File(layer) => &layer.path,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept(Vec<Change>);

/// What one entry changed. `folder` is the entry's own.
pub struct Journal {
    folder: PathBuf,
    kept: Kept,
}

pub(super) fn hash(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes).as_slice())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The hash of a file of any length.
pub(super) fn hash_of_file(path: &Path) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(hex(hash.finalize().as_slice()))
}

/// A file of the person as it is now: nothing if there is none, an error if it is
/// something else than a plain file of a sensible length.
pub fn there(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let other = |text: &str| Err(std::io::Error::other(text));
    match fs::metadata(path) {
        Ok(about) if !about.is_file() => other("is no plain file"),
        Ok(about) if about.len() > MOST_BYTES => other("is too large"),
        Ok(_) => Ok(Some(fs::read(path)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if path.symlink_metadata().is_ok() {
                return other("is a link to something that is not there now");
            }
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The same as text. Bytes that are none would not be shown as they are.
pub fn text_there(path: &Path) -> std::io::Result<Option<String>> {
    let text = there(path)?.map(String::from_utf8).transpose();
    text.map_err(|_| std::io::Error::other("is no text"))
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
    pub(super) added: Added,
}

/// Settings of an agent as a map; an empty file counts as one without any.
pub(super) fn parsed(text: &str) -> Result<Map<String, Value>> {
    match text.trim() {
        "" => Ok(Map::new()),
        text => Ok(serde_json::from_str(text)?),
    }
}

/// What these settings would be. Nothing if they have it already, an error if they
/// cannot be read, so that nothing overwrites them.
pub(super) fn settled_text(
    old: Option<String>,
    kind: Kind,
    value: &Value,
    both: &Path,
) -> Result<Option<Settled>> {
    let mut all = parsed(old.as_deref().unwrap_or_default())?;
    let Some(added) = settings::add(&mut all, kind, value, &both.to_string_lossy()) else {
        return Ok(None);
    };
    let new = written(&all, old.as_deref().unwrap_or_default())?;
    Ok(Some(Settled { old, new, added }))
}

/// What an agent's settings would be with this in them, for the entry of this folder.
fn settled(folder: &Path, path: &Path, kind: Kind, value: &Value) -> Result<Option<Settled>> {
    settled_text(text_there(path)?, kind, value, &folder.join(BOTH))
}

impl Settled {
    /// The script that it makes beside the settings, if it does.
    pub fn script(&self) -> Option<&str> {
        self.added.both.as_deref()
    }
}

impl Journal {
    pub fn open(folder: &Path) -> Result<Self> {
        Ok(Self {
            kept: yebisu_gallery::read_json(&folder.join(FILE))?,
            folder: folder.to_owned(),
        })
    }

    /// Where it lies from then on.
    pub fn put_aside(folder: &Path) -> Result<PathBuf> {
        let aside = folder.join("backup/journal.json");
        fs::create_dir_all(folder.join("backup"))?;
        fs::rename(folder.join(FILE), &aside)?;
        Ok(aside)
    }

    pub fn is_empty(&self) -> bool {
        self.kept.0.is_empty()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Where it is written down.
    pub fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    /// Those of the other entries.
    pub(super) fn others(&self) -> Vec<Self> {
        let all = self.folder.parent().map(fs::read_dir);
        let all = all.into_iter().flatten().flatten().flatten();
        all.map(|entry| entry.path())
            .filter(|folder| *folder != self.folder && folder.join(FILE).is_file())
            .filter_map(|folder| Self::open(&folder).ok())
            .collect()
    }

    /// The same without links that wait.
    pub fn in_place(&self) -> impl Iterator<Item = &Path> {
        let puts = self.kept.0.iter().filter(|change| match change {
            Change::Folder(_) => false,
            Change::Link(at, to) => fs::read_link(at).is_ok_and(|now| now == *to),
            Change::File(layer) => layer.path.exists(),
        });
        puts.map(Change::path)
    }

    /// Everything that it put somewhere, and not the folders around that.
    pub fn puts(&self) -> impl Iterator<Item = &Path> {
        let puts = self.kept.0.iter();
        puts.filter(|change| !matches!(change, Change::Folder(_)))
            .map(Change::path)
    }

    /// Its changes to files.
    pub(super) fn files(&self) -> impl Iterator<Item = &Layer> {
        self.kept.0.iter().filter_map(|change| match change {
            Change::File(layer) => Some(&**layer),
            _ => None,
        })
    }

    /// Its links that are there, and where they lead.
    pub(super) fn links(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.kept.0.iter().filter_map(|change| match change {
            Change::Link(at, to) if fs::read_link(at).is_ok_and(|now| now == *to) => {
                Some((at.as_path(), to.as_path()))
            }
            _ => None,
        })
    }

    /// Where the link of this entry leads that takes this place once it is free.
    pub(super) fn waits_for(&self, at: &Path) -> Option<&Path> {
        self.kept.0.iter().find_map(|change| match change {
            Change::Link(path, to) if path == at => Some(to.as_path()),
            _ => None,
        })
    }

    pub(super) fn layers(&mut self) -> impl Iterator<Item = &mut Layer> {
        self.kept.0.iter_mut().filter_map(|change| match change {
            Change::File(layer) => Some(&mut **layer),
            _ => None,
        })
    }

    fn keep(&mut self, change: Change) -> Result<()> {
        self.kept.0.push(change);
        self.save()
    }

    pub(super) fn save(&self) -> Result<()> {
        let path = self.folder.join(FILE);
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

    /// Keeps these bytes of the person's file in the entry's folder.
    pub(super) fn copy_of(&self, path: &Path, bytes: &[u8]) -> Result<PathBuf> {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let to = (1..)
            .map(|count| self.folder.join("backup").join(format!("{name}.{count}")))
            .find(|to| !to.exists());
        let to = to.unwrap_or_default();
        yebisu_gallery::write(&to, bytes)?;
        Ok(to)
    }

    /// A link where nothing is. Says whether it came in.
    pub fn link(&mut self, at: &Path, to: &Path) -> Result<bool> {
        let change = Change::Link(at.to_owned(), to.to_owned());
        if at.symlink_metadata().is_ok() {
            // It takes its place when the other entry goes.
            if self.others().iter().any(|other| other.has_link(at)) {
                self.keep(change)?;
            }
            return Ok(false);
        }
        self.make_room(at)?;
        self.keep(change)?;
        symlink(to, at)?;
        Ok(true)
    }

    fn has_link(&self, at: &Path) -> bool {
        let mut kept = self.kept.0.iter();
        kept.any(|change| matches!(change, Change::Link(path, _) if path == at))
    }

    /// Writes a file. `old` is what the person saw there: something else is never
    /// written over. `script` is what a script got and what it made of that, if it was
    /// one. Says whether anything changed.
    pub fn put(
        &mut self,
        path: &Path,
        from: &Path,
        old: Option<&str>,
        script: Option<[&str; 2]>,
    ) -> Result<bool> {
        let stays = |why: &str| {
            let path = path.display();
            Error::Refused(format!("{path} {why} and stays as it is."))
        };
        let Some(old) = old else {
            if path.symlink_metadata().is_ok() {
                return Err(stays("is there now"));
            }
            return self.put_new(path, from, script).map(|()| true);
        };
        let new = text_there(from)?.ok_or_else(|| gone(from))?;
        if text_there(path)?.as_deref() != Some(old) {
            return Err(stays("was changed in this moment"));
        }
        // If another entry brought the same, it must not go with that one.
        if old != new || self.is_shared(path) {
            let what = self.what(path, script)?;
            self.write(path, Some(old), &new, what)?;
        }
        Ok(old != new)
    }

    fn what(&self, path: &Path, script: Option<[&str; 2]>) -> Result<What> {
        let Some([seen, made]) = script else {
            return Ok(What::Whole);
        };
        Ok(What::Script {
            seen: self.copy_of(path, seen.as_bytes())?,
            made: self.copy_of(path, made.as_bytes())?,
        })
    }

    /// Nothing was there. A file of any length can come.
    fn put_new(&mut self, path: &Path, from: &Path, script: Option<[&str; 2]>) -> Result<()> {
        let hash = hash_of_file(from)?;
        let what = self.what(path, script)?;
        self.make_room(path)?;
        let layer = Layer {
            path: path.to_owned(),
            order: self.next_order(),
            before: None,
            hash,
            what,
        };
        self.keep(Change::File(Box::new(layer)))?;
        let mut fresh = path.as_os_str().to_owned();
        fresh.push(format!(".new-{}", std::process::id()));
        let moved = fs::copy(from, &fresh).and_then(|_| fs::rename(&fresh, path));
        if moved.is_err() {
            let _ = fs::remove_file(&fresh);
        }
        Ok(moved?)
    }

    /// Whether another entry changed this file too.
    fn is_shared(&self, path: &Path) -> bool {
        let real = real(path);
        let mut others = self.others();
        others
            .iter_mut()
            .any(|other| other.layers().any(|layer| real == layer.real()))
    }

    fn next_order(&mut self) -> u64 {
        let mut all = self.others();
        let orders = all.iter_mut().flat_map(Self::layers).map(|one| one.order);
        let last = orders.max().unwrap_or_default();
        let own = self.layers().map(|one| one.order).max();
        last.max(own.unwrap_or_default()) + 1
    }

    fn write(&mut self, path: &Path, old: Option<&str>, new: &str, what: What) -> Result<()> {
        self.make_room(path)?;
        let before = old.map(|old| self.copy_of(path, old.as_bytes()));
        let layer = Layer {
            path: path.to_owned(),
            order: self.next_order(),
            before: before.transpose()?,
            hash: hash(new.as_bytes()),
            what,
        };
        self.keep(Change::File(Box::new(layer)))?;
        // Where a link leads, the person's file stays one.
        Ok(yebisu_gallery::write(&real(path), new.as_bytes())?)
    }

    pub fn settle(&mut self, path: &Path, kind: Kind, value: &Value) -> Result<bool> {
        let settled = settled(&self.folder, path, kind, value)?;
        let what = |added: Added| What::Setting {
            kind,
            value: value.clone(),
            added,
        };
        let Some(settled) = settled else {
            // If another entry brought it, it must not go with that one.
            if let Some(old) = text_there(path)?
                && self.is_shared(path)
            {
                self.write(path, Some(&old), &old, what(Added::default()))?;
            }
            return Ok(false);
        };
        self.write_both(&settled.added)?;
        let (old, new) = (settled.old.as_deref(), &settled.new);
        self.write(path, old, new, what(settled.added.clone()))?;
        Ok(true)
    }

    pub(super) fn write_both(&self, added: &Added) -> Result<()> {
        if let Some(script) = &added.both {
            yebisu_gallery::write(&self.folder.join(BOTH), script.as_bytes())?;
        }
        Ok(())
    }

    pub(super) fn both(&self) -> PathBuf {
        self.folder.join(BOTH)
    }

    /// Takes everything out again, the last first. Returns what the person should
    /// know: a file that somebody changed since stays as it is.
    pub fn undo(&mut self) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        let mut settings = Vec::new();
        while let Some(change) = self.kept.0.last().cloned() {
            if let Err(error) = self.undo_one(&change, &mut notes) {
                let path = change.path().display();
                notes.push(format!("{path} could not be put back as it was: {error}"));
            }
            if let Change::File(layer) = &change
                && matches!(layer.what, What::Setting { .. })
            {
                settings.push(layer.path.clone());
            }
            self.kept.0.pop();
            self.save()?;
        }
        // The person may have built it into something of their own.
        let both = self.both();
        let name = both.to_string_lossy().into_owned();
        let is_named = |path: &PathBuf| {
            let text = fs::read(path).unwrap_or_default();
            String::from_utf8_lossy(&text).contains(&name)
        };
        match settings.iter().find(|path| is_named(path)) {
            Some(path) => notes.push(format!(
                "{} still names {name}, so that stays.",
                path.display()
            )),
            None => yebisu_gallery::remove(&both)?,
        }
        Ok(notes)
    }

    fn undo_one(&self, change: &Change, notes: &mut Vec<String>) -> Result<()> {
        match change {
            Change::Folder(path) => {
                // Only while it is empty. Another entry that is in it takes it over.
                if fs::remove_dir(path).is_err() && path.is_dir() {
                    let mut others = self.others();
                    let is_in = |other: &&mut Self| {
                        let mut puts = other.puts();
                        puts.any(|put| put.starts_with(path))
                    };
                    if let Some(other) = others.iter_mut().find(is_in) {
                        other.kept.0.insert(0, change.clone());
                        other.save()?;
                    }
                }
            }
            Change::Link(at, to) => {
                if !fs::read_link(at).is_ok_and(|now| now == *to) {
                    return Ok(());
                }
                fs::remove_file(at)?;
                let others = self.others();
                if let Some(to) = others.iter().find_map(|other| other.waits_for(at)) {
                    symlink(to, at)?;
                }
            }
            Change::File(layer) => self.take_off(layer, notes)?,
        }
        Ok(())
    }
}

fn gone(path: &Path) -> Error {
    Error::Refused(format!("{} is not there.", path.display()))
}

/// Where a link of the person leads, which stays one.
pub(super) fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
