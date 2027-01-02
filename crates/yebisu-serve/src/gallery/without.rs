//! The person's files as they will be once what one entry put there is gone. An update
//! takes the old version back first, so what it changes is worked out from these, and not
//! from what the old version left there. Nothing is changed by looking.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{
    journal::{Journal, real, there},
    layers::{is_as_it_came, without},
    made::is_same_file,
};

/// What is at a path then.
enum At {
    Nothing,
    /// What is now at this one, which is the same unless another entry's link waits.
    Path(PathBuf),
    /// A file with this text.
    File(Vec<u8>),
}

pub struct Without {
    /// Nothing if it put nothing there, or nothing can be taken back.
    own: Option<Journal>,
    others: Vec<Journal>,
}

impl Without {
    /// The files as they are, for when the entry has been taken back.
    pub fn nothing() -> Self {
        Self {
            own: None,
            others: Vec::new(),
        }
    }

    /// `folder` is the entry's own.
    pub fn new(folder: &Path) -> Self {
        let own = Journal::open(folder).ok();
        let own = own.filter(|journal| !journal.is_empty());
        let others = own.as_ref().map(Journal::others);
        Self {
            others: others.unwrap_or_default(),
            own,
        }
    }

    fn at(&self, path: &Path) -> io::Result<At> {
        let Some(own) = &self.own else {
            return Ok(At::Path(path.to_owned()));
        };
        for (at, _) in own.links() {
            if let Ok(rest) = path.strip_prefix(at) {
                return Ok(self.next(at, rest));
            }
        }
        let real = real(path);
        let own: Vec<_> = own.files().filter(|layer| layer.real() == real).collect();
        let Some(first) = own.iter().map(|layer| layer.order).min() else {
            return Ok(At::Path(path.to_owned()));
        };
        let now = match there(&real) {
            Ok(now) => now,
            Err(_) if own.iter().any(|layer| is_as_it_came(&real, layer)) => {
                return Ok(self.next(path, Path::new("")));
            }
            Err(error) => return Err(error),
        };
        let others = self.others.iter().flat_map(|other| {
            let layers = other.files();
            let layers = layers.filter(|layer| layer.order > first && layer.real() == real);
            layers.map(|layer| (layer, Some(other.both())))
        });
        let own = own.into_iter().map(|layer| (layer, None));
        let was_there = now.is_some();
        Ok(match without(now, own.chain(others).collect()) {
            Some(bytes) => At::File(bytes),
            None if was_there => self.next(path, Path::new("")),
            None => At::Nothing,
        })
    }

    /// What comes where nothing is any more: the link of another entry that waits.
    fn next(&self, at: &Path, rest: &Path) -> At {
        let mut others = self.others.iter();
        match others.find_map(|other| other.waits_for(at)) {
            Some(to) if rest.as_os_str().is_empty() => At::Path(to.to_owned()),
            Some(to) => At::Path(to.join(rest)),
            None => At::Nothing,
        }
    }

    /// Whether anything is there, be it a link to nothing.
    pub fn is_there(&self, path: &Path) -> bool {
        match self.at(path) {
            Ok(At::Nothing) => false,
            Ok(At::Path(path)) => path.symlink_metadata().is_ok(),
            Ok(At::File(_)) | Err(_) => true,
        }
    }

    pub fn is_folder(&self, path: &Path) -> bool {
        matches!(self.at(path), Ok(At::Path(path)) if path.is_dir())
    }

    /// Like [`there`].
    pub fn bytes(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        match self.at(path)? {
            At::Nothing => Ok(None),
            At::Path(path) => there(&path),
            At::File(bytes) => Ok(Some(bytes)),
        }
    }

    /// The same as text. Bytes that are none would not be shown as they are.
    pub fn text(&self, path: &Path) -> io::Result<Option<String>> {
        let text = self.bytes(path)?.map(String::from_utf8).transpose();
        text.map_err(|_| io::Error::other("is no text"))
    }

    /// Whether a plain file with the bytes of another one is there.
    pub fn has_same(&self, path: &Path, as_this: &Path) -> bool {
        match self.at(path) {
            Ok(At::Path(path)) => is_same_file(as_this, &path),
            Ok(At::File(bytes)) => {
                let length = fs::metadata(as_this).map(|about| (about.is_file(), about.len()));
                length.is_ok_and(|length| length == (true, bytes.len() as u64))
                    && fs::read(as_this).is_ok_and(|other| other == bytes)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "without_tests.rs"]
mod tests;
