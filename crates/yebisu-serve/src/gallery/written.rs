//! A file of an entry as it is written here. Most are the entry's own, bytes for bytes.
//! Where a text names Herdr's usual folder or its program, or a terminal will start it, what
//! is written is another one; the card, the comparison with what is there and the writing
//! all go by this one.

use std::{
    fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use super::{journal::text_there, made::is_same_file};
use crate::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    /// The entry's file.
    from: PathBuf,
    /// What is written in its place, if that is another one.
    text: Option<String>,
    /// It is started by its name.
    is_program: bool,
}

impl From<PathBuf> for Written {
    fn from(from: PathBuf) -> Self {
        Self::new(from, None)
    }
}

impl Written {
    pub fn new(from: PathBuf, text: Option<String>) -> Self {
        Self {
            from,
            text,
            is_program: false,
        }
    }

    /// The same for one that nothing but its name starts, whatever rights the entry's has.
    pub fn program(self, is_program: bool) -> Self {
        Self { is_program, ..self }
    }

    /// Like [`text_there`].
    pub fn text(&self) -> io::Result<Option<String>> {
        match &self.text {
            Some(text) => Ok(Some(text.clone())),
            None => text_there(&self.from),
        }
    }

    /// The entry's text and the one in its place, if there is another one.
    pub fn change(&self) -> Option<(String, &str)> {
        let text = self.text.as_deref()?;
        Some((fs::read_to_string(&self.from).ok()?, text))
    }

    pub fn is_same_as(&self, there: &Path) -> bool {
        match &self.text {
            Some(text) => {
                let length = fs::metadata(there).map(|about| (about.is_file(), about.len()));
                length.is_ok_and(|length| length == (true, text.len() as u64))
                    && fs::read(there).is_ok_and(|there| there == text.as_bytes())
            }
            None => is_same_file(&self.from, there),
        }
    }

    /// The same for what would be there.
    pub fn has_bytes(&self, bytes: &[u8]) -> bool {
        match &self.text {
            Some(text) => text.as_bytes() == bytes,
            None => {
                let length = fs::metadata(&self.from).map(|about| (about.is_file(), about.len()));
                length.is_ok_and(|length| length == (true, bytes.len() as u64))
                    && fs::read(&self.from).is_ok_and(|own| own == bytes)
            }
        }
    }

    /// A file with it, for copying: the entry's own, or one that is made at `fresh` with the
    /// rights of that.
    pub fn file(&self, fresh: PathBuf) -> Result<PathBuf> {
        let mut mode = fs::metadata(&self.from)?.permissions().mode();
        let is_ready = !self.is_program || mode & 0o100 != 0;
        if self.is_program {
            mode |= 0o755;
        }
        match &self.text {
            None if is_ready => return Ok(self.from.clone()),
            None => {
                if let Some(folder) = fresh.parent() {
                    fs::create_dir_all(folder)?;
                }
                fs::copy(&self.from, &fresh)?;
            }
            Some(text) => yebisu_gallery::write(&fresh, text.as_bytes())?,
        }
        fs::set_permissions(&fresh, fs::Permissions::from_mode(mode))?;
        Ok(fresh)
    }
}
