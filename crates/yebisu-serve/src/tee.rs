//! Reads messages and keeps their bytes, so that they pass on unchanged.

use std::io::{Read, Result};

pub struct Tee<R> {
    from: R,
    kept: Vec<u8>,
}

impl<R> Tee<R> {
    pub fn new(from: R) -> Self {
        Self {
            from,
            kept: Vec::new(),
        }
    }

    /// Everything read since the last call.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.kept)
    }
}

impl<R: Read> Read for Tee<R> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let count = self.from.read(buffer)?;
        self.kept.extend(buffer.iter().take(count));
        Ok(count)
    }
}
