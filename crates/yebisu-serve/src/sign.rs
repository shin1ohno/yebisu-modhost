//! Whether the client is still there. It says something every few seconds, but on
//! a slow line a large picture keeps its words from being asked for and answered.
//! So each part of a picture that it takes is a sign of it as well.

use std::{
    io::{ErrorKind, Read, Result, Write},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Small enough that a slow line takes one well within the patience.
const PART: usize = 16 << 10;

/// When the client took something last.
#[derive(Clone)]
pub struct Sign(Arc<Mutex<Instant>>);

impl Default for Sign {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Instant::now())))
    }
}

impl Sign {
    fn age(&self) -> Duration {
        let last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.elapsed()
    }

    pub fn write_all(&self, to: &mut impl Write, bytes: &[u8]) -> Result<()> {
        for part in bytes.chunks(PART) {
            to.write_all(part)?;
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        }
        Ok(())
    }
}

/// Reads from a stream that stops waiting after a while, and goes on as long as
/// the other direction moves.
pub struct Patient<R> {
    pub stream: R,
    pub sign: Sign,
    /// The stream's own time for reading.
    pub silence: Duration,
}

impl<R: Read> Read for Patient<R> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        loop {
            match self.stream.read(buffer) {
                Err(error)
                    if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
                        && self.sign.age() < self.silence => {}
                other => return other,
            }
        }
    }
}

#[cfg(test)]
#[path = "sign_tests.rs"]
mod tests;
