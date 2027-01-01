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
    journal::{Journal, hash, hash_of_file, parsed, real, settled_text, there, written},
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

fn text(bytes: Option<&[u8]>) -> Option<String> {
    String::from_utf8(bytes.unwrap_or_default().to_vec()).ok()
}

impl Layer {
    pub fn real(&self) -> PathBuf {
        real(&self.path)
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
                parted(&seen, &made, &now)
            }
            What::Setting { kind, added, .. } => {
                let mut all = parsed(&now)?;
                settings::take_out(&mut all, *kind, added);
                Some(match all == parsed(&was)? {
                    true => was,
                    false => written(&all, &now)?,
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

    /// Lays it on `base`. `had` is the file with it, before it was lifted.
    fn on(&mut self, base: Option<Vec<u8>>, had: &[u8], of: &Journal) -> Result<Vec<u8>> {
        let old = text(base.as_deref());
        let new = match (&mut self.what, old) {
            (What::Script { seen, made }, Some(old)) => {
                let (seen, made) = (fs::read_to_string(seen)?, fs::read_to_string(made)?);
                match merged(&seen, &made, &old) {
                    Ok(new) => new.unwrap_or(old).into_bytes(),
                    Err(_) => had.to_vec(),
                }
            }
            (What::Setting { kind, value, added }, Some(old)) => {
                let base = base.is_some().then(|| old.clone());
                match settled_text(base, *kind, value, &of.both())? {
                    Some(settled) => {
                        of.write_both(&settled.added)?;
                        *added = settled.added;
                        settled.new.into_bytes()
                    }
                    None => {
                        *added = Added::default();
                        old.into_bytes()
                    }
                }
            }
            _ => had.to_vec(),
        };
        let before = base.map(|base| of.copy_of(&self.path, &base));
        self.before = before.transpose()?;
        self.hash = hash(&new);
        Ok(new)
    }
}

impl Journal {
    /// Takes one change out of its file, whatever other entries did to that since.
    pub(super) fn take_off(&self, layer: &Layer, notes: &mut Vec<String>) -> Result<()> {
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
                return Ok(fs::remove_file(&path)?);
            }
            Err(error) => return Err(error.into()),
        };
        let mut file = now.clone();
        let mut lifted = Vec::new();
        for (at, one) in later {
            if let Taken::To(below) = one.off(file.as_deref())? {
                lifted.push((at, one, std::mem::replace(&mut file, below)));
            }
        }
        let Taken::To(mut file) = layer.off(file.as_deref())? else {
            let kept = layer
                .before
                .as_ref()
                .map(|before| format!(" What it was before is in {}.", before.display()));
            let (path, kept) = (layer.path.display(), kept.unwrap_or_default());
            notes.push(format!(
                "{path} was changed since and stays as it is.{kept}"
            ));
            return Ok(());
        };
        let mut changed = Vec::new();
        for (at, mut one, had) in lifted.into_iter().rev() {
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
        match file {
            _ if file == now => Ok(()),
            Some(bytes) => Ok(yebisu_gallery::write(&path, &bytes)?),
            None => Ok(yebisu_gallery::remove(&layer.path)?),
        }
    }
}

fn is_as_it_came(path: &Path, layer: &Layer) -> bool {
    layer.before.is_none() && hash_of_file(path).is_ok_and(|now| now == layer.hash)
}
