//! One file of the person, changed by several entries one after the other. Each change
//! is a layer on what was there. To take one out of the middle, the later ones are
//! lifted, and laid on what is then there. So every entry goes alone, and the last one
//! leaves the file as the person had it, to the last space.

use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use yebisu_gallery::setup::settings::{self, Added, Kind};

use super::{
    journal::{Journal, hash, hash_of_file, line_of, parsed, real, settled_text, there, written},
    kept::How,
    merge::{merged, parted},
};
use crate::Result;

/// What was done to the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum What {
    /// All of it is the entry's.
    Whole,
    /// A script changed a copy of it: what that got, and what it made.
    Script { seen: PathBuf, made: PathBuf },
    /// Something came into an agent's settings.
    Setting {
        kind: Kind,
        value: Value,
        added: Added,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Layer {
    pub path: PathBuf,
    /// Later ones have higher numbers, over all entries.
    pub order: u64,
    /// The copy of what was there; nothing if there was no file.
    pub before: Option<PathBuf>,
    /// Of what it became.
    pub hash: String,
    pub what: What,
}

enum Taken {
    /// The file without the change; nothing if it goes.
    To(Option<Vec<u8>>),
    /// Somebody changed the same part since.
    Stays,
}

/// What came of taking a change out of its file.
pub(super) struct Off {
    /// Why the person's file is not back as they had it.
    pub how: Option<How>,
    /// Its status line was still there as the entry wrote it, so nothing runs the script
    /// of that any more.
    pub has_line: bool,
}

fn text(bytes: Option<&[u8]>) -> Option<String> {
    String::from_utf8(bytes.unwrap_or_default().to_vec()).ok()
}

impl Layer {
    pub fn real(&self) -> PathBuf {
        real(&self.path)
    }

    /// The status line of a script with two of them, if it made one.
    pub fn both(&self) -> Option<&str> {
        match &self.what {
            What::Setting { added, .. } if added.both.is_some() => {
                added.value.get("command")?.as_str()
            }
            _ => None,
        }
    }

    /// Whether these settings have that line.
    fn has_line(&self, now: Option<&[u8]>) -> bool {
        let now = text(now).and_then(|text| parsed(&text).ok());
        now.is_some_and(|now| line_of(&now) == self.both())
    }

    /// The copies that it needs.
    pub fn copies(&self) -> impl Iterator<Item = &Path> {
        let script = match &self.what {
            What::Script { seen, made } => vec![seen, made],
            _ => Vec::new(),
        };
        let all = self.before.iter().chain(script);
        all.map(PathBuf::as_path)
    }

    fn off(&self, now: Option<&[u8]>) -> Result<Taken> {
        let before = self.before.as_ref().map(fs::read).transpose()?;
        let Some(bytes) = now else {
            return Ok(Taken::To(None));
        };
        if hash(bytes) == self.hash || before.as_deref() == now {
            return Ok(Taken::To(before));
        }
        let (Some(now), Some(was)) = (text(now), text(before.as_deref())) else {
            return Ok(Taken::Stays);
        };
        let without = match &self.what {
            What::Whole => None,
            What::Script { seen, made } => {
                let (seen, made) = (fs::read_to_string(seen)?, fs::read_to_string(made)?);
                // What it changed here, which is less than the script did if something
                // that it saw was not there.
                let laid = match merged(&seen, &made, &was) {
                    Ok(laid) => laid.unwrap_or_else(|| was.clone()),
                    Err(laid) => laid,
                };
                parted(&was, &laid, &now)
            }
            What::Setting { kind, added, .. } => {
                let mut all = parsed(&now)?;
                settings::take_out(&mut all, *kind, added);
                // Where nothing is left to take out, not even a space changes.
                Some(if all == parsed(&now)? {
                    now
                } else if all == parsed(&was)? {
                    was
                } else {
                    written(&all, &now)?
                })
            }
        };
        // A file that only the entry had made, with nothing else in it.
        let is_empty = |text: &str| before.is_none() && ["", "{}"].contains(&text.trim());
        Ok(match without {
            Some(text) if is_empty(&text) => Taken::To(None),
            Some(text) => Taken::To(Some(text.into_bytes())),
            None => Taken::Stays,
        })
    }

    /// The file with it on `base`, and what it adds there to settings. `had` is the file
    /// with it, before it was lifted; `both` is the script of its entry for status lines.
    fn laid(
        &self,
        base: Option<&[u8]>,
        had: &[u8],
        both: &Path,
    ) -> Result<(Vec<u8>, Option<Added>)> {
        Ok(match (&self.what, text(base)) {
            (What::Script { seen, made }, Some(old)) => {
                let (seen, made) = (fs::read_to_string(seen)?, fs::read_to_string(made)?);
                let new = match merged(&seen, &made, &old) {
                    Ok(new) => new.unwrap_or(old).into_bytes(),
                    Err(_) => had.to_vec(),
                };
                (new, None)
            }
            (What::Setting { kind, value, .. }, Some(old)) => {
                let base = base.is_some().then(|| old.clone());
                match settled_text(base, *kind, value, both)? {
                    Some(settled) => (settled.new.into_bytes(), Some(settled.added)),
                    None => (old.into_bytes(), Some(Added::default())),
                }
            }
            _ => (had.to_vec(), None),
        })
    }

    /// Lays it on `base`, and writes down what that was.
    fn on(&mut self, base: Option<Vec<u8>>, had: &[u8], of: &Journal) -> Result<Vec<u8>> {
        let both = of.both();
        let (new, adds) = self.laid(base.as_deref(), had, &both)?;
        let is_needless = self.both().is_some() && self.has_line(Some(had));
        if let (What::Setting { added, .. }, Some(adds)) = (&mut self.what, adds) {
            match &adds.both {
                Some(script) => yebisu_gallery::write(&both, script.as_bytes())?,
                None if is_needless => yebisu_gallery::remove(&both)?,
                None => {}
            }
            *added = adds;
        }
        let before = base.map(|base| of.copy_of(&self.path, &base));
        self.before = before.transpose()?;
        self.hash = hash(&new);
        Ok(new)
    }
}

/// A layer, and the script for status lines of another entry if it is one of that.
type Of<'a> = (&'a Layer, Option<PathBuf>);

/// What a file will be once the layers of one entry are taken off it, without changing
/// anything. A layer that somebody wrote over stays, as it does then.
pub(super) fn without(now: Option<Vec<u8>>, mut layers: Vec<Of<'_>>) -> Option<Vec<u8>> {
    // What is gone stays gone.
    now.as_ref()?;
    layers.sort_by_key(|(layer, _)| Reverse(layer.order));
    let mut file = now;
    let mut lifted = Vec::new();
    for (layer, both) in layers {
        let Ok(Taken::To(below)) = layer.off(file.as_deref()) else {
            continue;
        };
        let had = std::mem::replace(&mut file, below);
        lifted.extend(both.map(|both| (layer, both, had.unwrap_or_default())));
    }
    for (layer, both, had) in lifted.into_iter().rev() {
        match layer.laid(file.as_deref(), &had, &both) {
            Ok((new, _)) => file = Some(new),
            Err(_) => file = Some(had),
        }
    }
    file
}

impl Journal {
    /// Takes one change out of its file, whatever other entries did to that since.
    pub(super) fn take_off(&self, layer: &Layer) -> Result<Off> {
        let path = layer.real();
        let mut others = self.others();
        let mut later = Vec::new();
        for (at, other) in others.iter_mut().enumerate() {
            let all = other.layers().map(|one| one.clone());
            let all = all.filter(|one| one.order > layer.order && one.real() == path);
            later.extend(all.map(|one| (at, one)));
        }
        later.sort_by_key(|(_, one)| Reverse(one.order));
        let now = match there(&path) {
            Ok(now) => now,
            // One that is too large to be changed came where nothing was.
            Err(_) if later.is_empty() && is_as_it_came(&path, layer) => {
                fs::remove_file(&path)?;
                self.give_way(&layer.path)?;
                return Ok(Off {
                    how: None,
                    has_line: false,
                });
            }
            Err(error) => return Err(error.into()),
        };
        // Somebody took it away. What the person had before is not there again by that.
        if now.is_none() {
            return Ok(Off {
                how: layer.before.is_some().then_some(How::Gone),
                has_line: false,
            });
        }
        let mut file = now.clone();
        let mut lifted = Vec::new();
        for (at, one) in later {
            if let Taken::To(below) = one.off(file.as_deref())? {
                lifted.push((at, one, std::mem::replace(&mut file, below)));
            }
        }
        let has_line = layer.has_line(file.as_deref());
        let Taken::To(mut file) = layer.off(file.as_deref())? else {
            return Ok(Off {
                how: Some(How::Changed),
                has_line,
            });
        };
        let mut needless = Vec::new();
        let mut changed = Vec::new();
        for (at, mut one, had) in lifted.into_iter().rev() {
            needless.extend(one.before.clone());
            file = Some(one.on(file, &had.unwrap_or_default(), &others[at])?);
            changed.push((at, one));
        }
        for (at, one) in changed {
            let other = &mut others[at];
            if let Some(old) = other.layers().find(|old| old.order == one.order) {
                *old = one;
            }
            other.save()?;
        }
        for copy in needless {
            yebisu_gallery::remove(&copy)?;
        }
        match file {
            _ if file == now => {}
            Some(bytes) => yebisu_gallery::write(&path, &bytes)?,
            None => {
                yebisu_gallery::remove(&layer.path)?;
                self.give_way(&layer.path)?;
            }
        }
        Ok(Off {
            how: None,
            has_line,
        })
    }
}

/// For one that is too large to be read.
pub(super) fn is_as_it_came(path: &Path, layer: &Layer) -> bool {
    layer.before.is_none() && hash_of_file(path).is_ok_and(|now| now == layer.hash)
}

#[cfg(test)]
#[path = "layers_tests.rs"]
mod tests;
