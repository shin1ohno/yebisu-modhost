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

use super::{
    kept::{self, How, Stayed},
    layers::{Layer, Off, What},
};
use crate::{Error, Result};

/// The longest file of the person that is changed.
pub const MOST_BYTES: u64 = 4 << 20;
const FILE: &str = "journal.json";
/// Copies of files as they were, each for as long as the change is there.
const BACKUP: &str = "backup";
/// What belongs to the list of changes in the folder of an entry.
pub(super) const OWN: [&str; 2] = [FILE, BACKUP];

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
/// cannot be read, so that nothing overwrites them. A script with two status lines would
/// be at `both`; one of the same entry that the person uses has its line already.
pub(super) fn settled_text(
    old: Option<String>,
    kind: Kind,
    value: &Value,
    both: &Path,
) -> Result<Option<Settled>> {
    let mut all = parsed(old.as_deref().unwrap_or_default())?;
    let folder = both.parent().unwrap_or(both);
    let runs = |command: &str| kind == Kind::StatusLine && kept::runs_script(command, folder);
    if line_of(&all).is_some_and(runs) {
        return Ok(None);
    }
    let Some(added) = settings::add(&mut all, kind, value, &both.to_string_lossy()) else {
        return Ok(None);
    };
    let new = written(&all, old.as_deref().unwrap_or_default())?;
    Ok(Some(Settled { old, new, added }))
}

/// The command of the status line.
pub(super) fn line_of(all: &Map<String, Value>) -> Option<&str> {
    all.get("statusLine")?.get("command")?.as_str()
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

    /// One that cannot be read, with the copies of the person's files that it names.
    /// Returns the folder where all that lies from then on.
    pub fn put_aside(folder: &Path) -> Result<PathBuf> {
        let aside = kept::keep_all(folder, &folder.join(BACKUP))?;
        fs::rename(folder.join(FILE), aside.join(FILE))?;
        Ok(aside)
    }

    pub fn is_empty(&self) -> bool {
        self.kept.0.is_empty()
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

    /// The folders that it made, each after the one that it is in.
    pub fn folders(&self) -> impl Iterator<Item = &Path> {
        let all = self.kept.0.iter();
        all.filter(|change| matches!(change, Change::Folder(_)))
            .map(Change::path)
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
        let all = self.all_links();
        all.filter(|(at, to)| fs::read_link(at).is_ok_and(|now| now == *to))
    }

    /// Whether a link leads to a copy that the entry keeps of one of its own folders, and
    /// not to what a script made.
    pub(super) fn is_copy(&self, leads: &Path) -> bool {
        let below = leads.strip_prefix(&self.folder);
        below.is_ok_and(|below| below.iter().take(2).any(|part| part == "files"))
    }

    /// Those that wait or were taken away too.
    pub(super) fn all_links(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.kept.0.iter().filter_map(|change| match change {
            Change::Link(at, to) => Some((at.as_path(), to.as_path())),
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
            .map(|count| self.folder.join(BACKUP).join(format!("{name}.{count}")))
            .find(|to| !to.exists());
        let to = to.unwrap_or_default();
        yebisu_gallery::write(&to, bytes)?;
        Ok(to)
    }

    /// A link where nothing is. Says whether it came in.
    pub fn link(&mut self, at: &Path, to: &Path) -> Result<bool> {
        let change = Change::Link(at.to_owned(), to.to_owned());
        if at.symlink_metadata().is_ok() {
            // It takes its place when what another entry has there goes.
            if self.others().iter().any(|other| other.has_put(at)) {
                self.keep(change)?;
            }
            return Ok(false);
        }
        self.make_room(at)?;
        self.keep(change)?;
        symlink(to, at)?;
        Ok(true)
    }

    fn has_put(&self, at: &Path) -> bool {
        self.puts().any(|put| put == at)
    }

    /// Lets the link of another entry come in where nothing is any more.
    pub(super) fn give_way(&self, at: &Path) -> Result<()> {
        let others = self.others();
        if let Some(to) = others.iter().find_map(|other| other.waits_for(at)) {
            symlink(to, at)?;
        }
        Ok(())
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
            self.kept.0.pop();
            self.save()?;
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
        let script = self.both();
        let text = match &what {
            What::Setting { added, .. } => added.both.clone(),
            _ => None,
        };
        let layer = Layer {
            path: path.to_owned(),
            order: self.next_order(),
            before: before.transpose()?,
            hash: hash(new.as_bytes()),
            what,
        };
        self.keep(Change::File(Box::new(layer)))?;
        if let Some(text) = text {
            yebisu_gallery::write(&script, text.as_bytes())?;
        }
        // Where a link leads, the person's file stays one.
        Ok(yebisu_gallery::write(&real(path), new.as_bytes())?)
    }

    pub fn settle(&mut self, path: &Path, kind: Kind, value: &Value) -> Result<bool> {
        let settled = settled_text(text_there(path)?, kind, value, &self.both())?;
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
        let (old, new) = (settled.old.as_deref(), &settled.new);
        self.write(path, old, new, what(settled.added.clone()))?;
        Ok(true)
    }

    /// The script with two status lines: the one that its change to the settings runs, or
    /// the first place that is free. One that stayed for the person is never written over.
    pub(super) fn both(&self) -> PathBuf {
        let own: Vec<&str> = self.files().filter_map(Layer::both).collect();
        let is_own = |path: &PathBuf| {
            let name = path.to_string_lossy();
            !path.exists() || own.iter().any(|command| command.contains(&*name))
        };
        kept::scripts(&self.folder).find(is_own).unwrap_or_default()
    }

    /// Whether the person has a script that one of them wrote.
    pub(super) fn left_script(&self) -> Option<PathBuf> {
        let own: Vec<&str> = self.files().filter_map(Layer::both).collect();
        let is_left = |path: &PathBuf| {
            let name = path.to_string_lossy();
            !own.iter().any(|command| command.contains(&*name))
        };
        let there = kept::scripts(&self.folder).take_while(|path| path.exists());
        there.into_iter().find(is_left)
    }

    /// Takes everything out again, the last first. Returns what is not as it was before:
    /// a file that somebody changed since stays as it is, and whatever of the person's does
    /// not come back to its place is kept for them.
    pub(super) fn take_back(&mut self) -> Result<Vec<Stayed>> {
        let mut stayed = Vec::new();
        while let Some(change) = self.kept.0.last().cloned() {
            match &change {
                Change::File(layer) => self.take_layer(layer, &mut stayed)?,
                other => {
                    if let Err(error) = self.undo_one(other) {
                        stayed.push(Stayed {
                            path: other.path().to_owned(),
                            how: How::Failed(error.to_string()),
                            kept: None,
                        });
                    }
                }
            }
            self.kept.0.pop();
            self.save()?;
            // Only this change needed them.
            if let Change::File(layer) = &change {
                for copy in layer.copies() {
                    yebisu_gallery::remove(copy)?;
                }
            }
        }
        Ok(stayed)
    }

    fn take_layer(&self, layer: &Layer, stayed: &mut Vec<Stayed>) -> Result<()> {
        let off = self.take_off(layer).unwrap_or_else(|error| Off {
            how: Some(How::Failed(error.to_string())),
            has_line: false,
        });
        if layer.both().is_some() {
            let script = self.both();
            match off.has_line {
                true => yebisu_gallery::remove(&script)?,
                // What somebody made of the line can run it from anywhere.
                false => stayed.push(Stayed {
                    path: layer.path.clone(),
                    how: How::Line(script),
                    kept: None,
                }),
            }
        }
        let Some(how) = off.how else {
            return Ok(());
        };
        // Of several changes of one entry to a file only the first one saw the person's.
        let real = layer.real();
        let mut own = self.files();
        let is_first = !own.any(|one| one.order < layer.order && one.real() == real);
        if how == How::Gone && !is_first {
            return Ok(());
        }
        let before = layer.before.as_ref().filter(|_| is_first);
        let name = layer.path.file_name().unwrap_or_default();
        let kept = before.map(|copy| kept::keep(&self.folder, &name.to_string_lossy(), copy));
        let kept = kept.transpose()?;
        let is_line = |one: &Stayed| matches!(one.how, How::Line(_));
        let mut all = stayed.iter_mut();
        match all.find(|one| one.path == layer.path && !is_line(one)) {
            Some(one) => one.kept = kept,
            None => stayed.push(Stayed {
                path: layer.path.clone(),
                how,
                kept,
            }),
        }
        Ok(())
    }

    fn undo_one(&self, change: &Change) -> Result<()> {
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
                self.give_way(at)?;
            }
            Change::File(_) => {}
        }
        Ok(())
    }
}

/// Where a script with two status lines would come, by the folder of its entry.
pub(super) fn both_of(folder: &Path) -> PathBuf {
    let journal = Journal::open(folder).unwrap_or_else(|_| Journal {
        folder: folder.to_owned(),
        kept: Kept::default(),
    });
    journal.both()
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
