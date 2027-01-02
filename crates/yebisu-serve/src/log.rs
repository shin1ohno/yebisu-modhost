//! Log files that do not grow for ever: when one is full it becomes the old one.

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::Result;

const MOST_BYTES: u64 = 4 << 20;

pub struct Log {
    path: PathBuf,
    most: u64,
    open: Mutex<Option<(File, u64)>>,
}

impl Log {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            most: MOST_BYTES,
            open: Mutex::default(),
        }
    }

    fn open(&self) -> Result<(File, u64)> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&self.path)?;
        let size = file.metadata()?.len();
        Ok((file, size))
    }

    /// Appends. A log that cannot be written must not stop anything.
    pub fn write(&self, bytes: &[u8]) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        if open.is_none() {
            *open = self.open().ok();
        }
        let Some((file, size)) = open.as_mut() else {
            return;
        };
        *size += bytes.len() as u64;
        if file.write_all(bytes).is_err() || *size > self.most {
            let mut old = self.path.clone().into_os_string();
            old.push(".old");
            let _ = fs::rename(&self.path, old);
            *open = None;
        }
    }

    /// One line with the time, in seconds since 1970.
    pub fn say(&self, text: impl std::fmt::Display) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs());
        let text = text.to_string().replace(char::is_control, " ");
        self.write(format!("{now} {text}\n").as_bytes());
    }

    /// Everything that comes, until its end.
    pub fn copy(&self, mut from: impl Read) {
        let mut buffer = vec![0; 16 << 10];
        while let Ok(count @ 1..) = from.read(&mut buffer) {
            self.write(buffer.get(..count).unwrap_or_default());
        }
    }
}

#[cfg(test)]
#[path = "log_tests.rs"]
mod tests;
