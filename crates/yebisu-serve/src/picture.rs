//! The last picture of Herdr's main window. A client that comes while the window
//! starts again sees it instead of nothing.

use std::sync::{Mutex, MutexGuard, PoisonError};

use yebisu_scene_wire::{
    Frame, FrameDecoder, FrameEncoder, HostControl, RawMessage, Update, Viewport,
};

use crate::Result;

/// A client starts a new epoch now and then, never so many at once.
const MOST_EPOCHS: u32 = 1000;

#[derive(Clone, Debug)]
pub struct Picture {
    title: String,
    window: u32,
    frame: Frame,
    viewport: Viewport,
}

/// What a client still sees of a window that is not there any more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// The windows that it takes for open.
    pub windows: Vec<u32>,
    /// Epoch and number of the last picture; nothing if this epoch has none.
    pub frame: Option<(u32, u32)>,
}

/// Reads along with what passes between the window and its client.
#[derive(Default)]
pub struct Album(Mutex<Shown>);

#[derive(Default)]
struct Shown {
    /// The client whose stream is read; a late word of the one before must not
    /// confuse it.
    client: u64,
    decoder: Option<FrameDecoder>,
    /// The title of each open main window.
    titles: Vec<(u32, String)>,
    /// What the client would be left with.
    memory: Memory,
    last: Option<Picture>,
}

impl Album {
    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new client said hello with this epoch.
    pub fn open(&self, client: u64, epoch: u32, viewport: Viewport) {
        let mut shown = self.shown();
        if client < shown.client {
            return;
        }
        shown.client = client;
        shown.decoder = FrameDecoder::starting_at(epoch, viewport).ok();
        shown.titles.clear();
        shown.memory = Memory::default();
    }

    /// The window hung up on this client. What the client still sees of it.
    pub fn leave(&self, client: u64) -> Memory {
        let mut shown = self.shown();
        if client != shown.client {
            return Memory::default();
        }
        shown.titles.clear();
        std::mem::take(&mut shown.memory)
    }

    /// The client started another epoch. Call it before the host hears of it.
    pub fn begin(&self, client: u64, epoch: u32, viewport: Option<Viewport>) {
        let mut shown = self.shown();
        let is_current = client == shown.client;
        if is_current {
            shown.memory.frame = None;
        }
        let Some(decoder) = shown.decoder.as_mut().filter(|_| is_current) else {
            return;
        };
        let viewport = viewport.unwrap_or(decoder.viewport());
        let steps = epoch.saturating_sub(decoder.epoch());
        let has_begun = steps <= MOST_EPOCHS && (0..steps).all(|_| decoder.begin(viewport).is_ok());
        if !has_begun {
            shown.decoder = None;
        }
    }

    /// The host sent this. What cannot be understood is the client's to judge.
    pub fn see(&self, client: u64, message: &RawMessage) {
        let mut shown = self.shown();
        let shown = &mut *shown;
        let is_current = client == shown.client;
        let Some(decoder) = shown.decoder.as_mut().filter(|_| is_current) else {
            return;
        };
        match decoder.apply(message) {
            Ok(Update::Frame(frame)) => {
                let viewport = decoder.viewport();
                let window = frame.scene.window;
                shown.memory.frame = Some((decoder.epoch(), frame.id));
                let title = shown.titles.iter().find(|(open, _)| *open == window);
                if let Some((_, title)) = title {
                    shown.last = Some(Picture {
                        title: title.clone(),
                        window,
                        frame,
                        viewport,
                    });
                }
            }
            Ok(Update::Control(HostControl::Window { win, title, main })) => {
                shown.titles.retain(|(open, _)| *open != win);
                if main {
                    shown.titles.push((win, title));
                }
                if !shown.memory.windows.contains(&win) {
                    shown.memory.windows.push(win);
                }
            }
            Ok(Update::Control(HostControl::Closed { win })) => {
                shown.titles.retain(|(open, _)| *open != win);
                shown.memory.windows.retain(|open| *open != win);
            }
            Ok(_) => {}
            Err(_) => shown.decoder = None,
        }
    }

    /// The last picture, if a client of this size can show it.
    pub fn last(&self, viewport: Viewport) -> Option<Picture> {
        let last = self.shown().last.clone();
        last.filter(|picture| picture.viewport == viewport)
    }
}

impl Picture {
    /// The messages that show it to a client in this epoch, and what it is then
    /// left with.
    pub fn to_bytes(&self, epoch: u32) -> Result<(Vec<u8>, Memory)> {
        let window = HostControl::Window {
            win: self.window,
            title: self.title.clone(),
            main: true,
        };
        let mut out = window.to_bytes(epoch)?;
        let mut encoder = FrameEncoder::new(epoch, self.viewport)?;
        encoder.set_main(self.window);
        let picture = encoder.encode(&self.frame.scene, &self.frame.notes)?;
        let picture = picture.unwrap_or_default();
        out.extend(picture.bytes);
        let memory = Memory {
            windows: vec![self.window],
            frame: picture.frame.map(|frame| (epoch, frame)),
        };
        Ok((out, memory))
    }
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
