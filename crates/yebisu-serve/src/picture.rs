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
    }

    /// The client started another epoch. Call it before the host hears of it.
    pub fn begin(&self, client: u64, epoch: u32, viewport: Option<Viewport>) {
        let mut shown = self.shown();
        let is_current = client == shown.client;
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
            }
            Ok(Update::Control(HostControl::Closed { win })) => {
                shown.titles.retain(|(open, _)| *open != win);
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
    /// The messages that show it to a client in this epoch.
    pub fn to_bytes(&self, epoch: u32) -> Result<Vec<u8>> {
        let window = HostControl::Window {
            win: self.window,
            title: self.title.clone(),
            main: true,
        };
        let mut out = window.to_bytes(epoch)?;
        let mut encoder = FrameEncoder::new(epoch, self.viewport)?;
        encoder.set_main(self.window);
        let picture = encoder.encode(&self.frame.scene, &self.frame.notes)?;
        out.extend(picture.unwrap_or_default().bytes);
        Ok(out)
    }
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
