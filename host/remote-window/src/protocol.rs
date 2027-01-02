//! The writer's half of a link: work in, bytes out. [`Binary`] speaks the wire
//! of docs/remote-scene.md in yebisu; `debug::Lines` the JSON lines of tools.

use std::collections::HashMap;

use yebisu_scene_wire::{Encoded, Error as WireError, FrameEncoder, HostControl, Scene, Viewport};

use crate::{
    Result,
    outbox::{Item, Restart, Shot, Work},
};

/// How often a scene above a limit is cut in half before it is given up.
const MAX_CUTS: usize = 8;
/// Characters of a text that did not fit.
const MAX_SHORT: usize = 1000;

/// One way of telling a client about windows.
pub(crate) trait Protocol: Send {
    /// Whether a frame may be sent now.
    fn is_ready(&self) -> bool;
    fn restart(&mut self, restart: Restart) -> Result<()>;
    fn acknowledge(&mut self, epoch: u32, frame: u32) -> Result<()>;
    fn set_main(&mut self, window: u32);
    fn close(&mut self, window: u32);
    fn control(&mut self, control: &HostControl, bytes: &mut Vec<u8>) -> Result<()>;
    fn frame(&mut self, shot: &Shot, bytes: &mut Vec<u8>) -> Result<Sent>;
    /// Everything made so far has left for the client.
    fn written(&mut self) -> Result<()> {
        Ok(())
    }
}

/// What became of a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    /// A new picture, or new notes.
    New,
    /// The client shows exactly this already.
    Same,
    /// It has to wait for an acknowledgement; try again then.
    Later,
    /// It was given up: it has a size the client no longer has, or nothing of
    /// it can be shown.
    Old,
}

/// Turns work into bytes. Keeps the last scene of every window for a client
/// that lost its own.
pub(crate) struct Teller {
    pub protocol: Box<dyn Protocol>,
    viewport: Viewport,
    last: HashMap<u32, Shot>,
    waiting: Vec<Shot>,
}

impl Teller {
    pub fn new(protocol: Box<dyn Protocol>, viewport: Viewport) -> Self {
        Self {
            protocol,
            viewport,
            last: HashMap::new(),
            waiting: Vec::new(),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.protocol.is_ready()
    }

    pub fn tell(&mut self, work: Work, bytes: &mut Vec<u8>) -> Result<()> {
        if let Some(restart) = work.restart {
            self.protocol.restart(restart)?;
            self.waiting.clear();
            if restart.viewport == self.viewport {
                self.waiting.extend(self.last.values().cloned());
            } else {
                self.last.clear();
            }
            self.viewport = restart.viewport;
        }
        for (epoch, frame) in work.acknowledged {
            self.protocol.acknowledge(epoch, frame)?;
        }
        for item in work.items {
            match item {
                Item::Control(control) => self.control(&control, bytes)?,
                Item::Main(window) => self.protocol.set_main(window),
                Item::Closed(window) => {
                    self.last.remove(&window);
                    self.waiting.retain(|shot| shot.scene.window != window);
                    self.protocol.close(window);
                    self.control(&HostControl::Closed { win: window }, bytes)?;
                }
            }
        }
        if let Some(shot) = work.shot {
            let window = shot.scene.window;
            self.waiting.retain(|old| old.scene.window != window);
            self.waiting.push(shot);
        }
        for shot in std::mem::take(&mut self.waiting) {
            if self.protocol.is_ready() {
                self.show(shot, bytes)?;
            } else {
                self.waiting.push(shot);
            }
        }
        Ok(())
    }

    fn show(&mut self, shot: Shot, bytes: &mut Vec<u8>) -> Result<()> {
        let window = shot.scene.window;
        match self.protocol.frame(&shot, bytes)? {
            Sent::Later => self.waiting.push(shot),
            Sent::Old => {}
            sent => {
                if shot.after_fling && sent == Sent::Same {
                    self.control(&HostControl::ScrollEdge { win: window }, bytes)?;
                }
                self.last.insert(window, shot);
            }
        }
        Ok(())
    }

    /// A message that cannot be sent costs itself, not the link. It is no
    /// `error` either: that says that the window has stopped.
    fn control(&mut self, control: &HostControl, bytes: &mut Vec<u8>) -> Result<()> {
        let start = bytes.len();
        let Err(error) = self.protocol.control(control, bytes) else {
            return Ok(());
        };
        bytes.truncate(start);
        log::warn!("remote window: a message is too long: {error}");
        self.protocol.control(&shortened(control), bytes)
    }
}

/// What is told in the place of a message that does not fit.
fn shortened(control: &HostControl) -> HostControl {
    let cut = |text: &str| {
        let mut short: String = text.chars().take(MAX_SHORT).collect();
        short.push('…');
        short
    };
    match control {
        HostControl::Window { win, title, main } => HostControl::Window {
            win: *win,
            title: cut(title),
            main: *main,
        },
        HostControl::Notify { tag, title, body } if tag.len() <= MAX_SHORT => HostControl::Notify {
            tag: tag.clone(),
            title: cut(title),
            body: cut(body),
        },
        _ => HostControl::Notify {
            tag: String::new(),
            title: "Too long to send".to_owned(),
            body: match control {
                HostControl::OpenUrl { .. } => {
                    "The host wanted to open an address that is too long."
                }
                _ => "The host had a message that is too long.",
            }
            .to_owned(),
        },
    }
}

/// The wire itself.
pub(crate) struct Binary {
    encoder: FrameEncoder,
}

impl Binary {
    pub fn new(start: Restart) -> Result<Self> {
        let encoder = FrameEncoder::new(start.epoch, start.viewport)?;
        Ok(Self { encoder })
    }
}

impl Protocol for Binary {
    fn is_ready(&self) -> bool {
        self.encoder.is_ready()
    }

    fn restart(&mut self, restart: Restart) -> Result<()> {
        Ok(self.encoder.restart(restart.epoch, restart.viewport)?)
    }

    fn acknowledge(&mut self, epoch: u32, frame: u32) -> Result<()> {
        Ok(self.encoder.acknowledge(epoch, frame)?)
    }

    fn set_main(&mut self, window: u32) {
        self.encoder.set_main(window);
    }

    fn close(&mut self, window: u32) {
        self.encoder.close(window);
    }

    fn control(&mut self, control: &HostControl, bytes: &mut Vec<u8>) -> Result<()> {
        bytes.extend(control.to_bytes(self.encoder.epoch())?);
        Ok(())
    }

    fn frame(&mut self, shot: &Shot, bytes: &mut Vec<u8>) -> Result<Sent> {
        let (sent, encoded) = encode(&mut self.encoder, shot)?;
        bytes.extend(encoded.map(|encoded| encoded.bytes).unwrap_or_default());
        Ok(sent)
    }
}

/// Encodes a scene. One above the limits of the client waits until the client
/// has let go of older ones, and then loses its topmost operations: a part of
/// a window is better than an old one.
pub(crate) fn encode(encoder: &mut FrameEncoder, shot: &Shot) -> Result<(Sent, Option<Encoded>)> {
    let result = encoder.encode(&shot.scene, &shot.notes);
    let first = match result {
        Ok(Some(encoded)) => return Ok((Sent::New, Some(encoded))),
        Ok(None) => return Ok((Sent::Same, None)),
        Err(WireError::Viewport) => return Ok((Sent::Old, None)),
        Err(WireError::Busy) => return Ok((Sent::Later, None)),
        Err(WireError::Limit { .. }) if !encoder.is_idle() => return Ok((Sent::Later, None)),
        Err(error @ WireError::Limit { .. }) => error,
        Err(error) => return Err(error.into()),
    };
    let mut scene = Scene::clone(&shot.scene);
    log::warn!(
        "remote window: {} operations are cut to fit: {first}",
        scene.ops.len()
    );
    for _ in 0..MAX_CUTS {
        scene.ops.truncate(scene.ops.len() / 2);
        match encoder.encode(&scene, &shot.notes) {
            Ok(Some(encoded)) => return Ok((Sent::New, Some(encoded))),
            Ok(None) => return Ok((Sent::Same, None)),
            Err(WireError::Limit { .. }) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok((Sent::Old, None))
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
