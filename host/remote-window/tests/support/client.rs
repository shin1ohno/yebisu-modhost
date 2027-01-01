//! The client's half, over a real socket: what the iPad does, without a
//! screen.

use std::{
    collections::VecDeque,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};

use yebisu_scene_wire::{
    ClientControl, ClientMessage, Frame, FrameDecoder, HostControl, Mods, Update, Viewport,
    read_message,
};

pub type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// How long a step may take.
pub const TIME: Duration = Duration::from_secs(10);

pub struct Client {
    stream: UnixStream,
    pub decoder: FrameDecoder,
    /// Front window last.
    pub windows: Vec<(u32, bool)>,
    pub frames: Vec<Frame>,
    pub heard: Vec<HostControl>,
    pub acknowledges: bool,
    /// What it would say if it did.
    pub unsaid: VecDeque<Vec<u8>>,
    pub counts: Counts,
}

/// What came over the link.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub bytes: usize,
    pub frames: usize,
    pub largest_frame: usize,
}

/// Counts what is read through it.
struct Counted<'a>(&'a mut UnixStream, usize);

impl Read for Counted<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.0.read(buffer)?;
        self.1 += count;
        Ok(count)
    }
}

impl Client {
    pub fn attach(path: &Path, viewport: Viewport) -> Outcome<Self> {
        let stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(TIME))?;
        let mut client = Self {
            stream,
            decoder: FrameDecoder::new(viewport)?,
            windows: Vec::new(),
            frames: Vec::new(),
            heard: Vec::new(),
            acknowledges: true,
            unsaid: VecDeque::new(),
            counts: Counts::default(),
        };
        client.send(ClientControl::Hello {
            version: "test".to_owned(),
            width: viewport.width,
            height: viewport.height,
            scale: viewport.scale,
            dark: true,
            locale: "ja-JP".to_owned(),
            reduce_motion: false,
        })?;
        Ok(client)
    }

    pub fn send(&mut self, control: ClientControl) -> Outcome {
        let bytes = ClientMessage::Control(control).to_bytes(self.decoder.epoch())?;
        self.stream.write_all(&bytes)?;
        Ok(())
    }

    pub fn raw(&mut self, bytes: &[u8]) -> Outcome {
        self.stream.write_all(bytes)?;
        Ok(())
    }

    pub fn front(&self) -> u32 {
        self.windows.last().map_or(0, |(win, _)| *win)
    }

    /// Takes one message.
    pub fn step(&mut self) -> Outcome {
        let mut stream = Counted(&mut self.stream, 0);
        let message = read_message(&mut stream)?.ok_or("the host hung up")?;
        let bytes = stream.1;
        self.counts.bytes += bytes;
        match self.decoder.apply(&message)? {
            Update::Frame(frame) => {
                self.counts.frames += 1;
                self.counts.largest_frame = self.counts.largest_frame.max(bytes);
                let bytes = self.decoder.acknowledgement(&frame)?;
                if self.acknowledges {
                    self.stream.write_all(&bytes)?;
                } else {
                    self.unsaid.push_back(bytes);
                }
                self.frames
                    .retain(|old| old.scene.window != frame.scene.window);
                self.frames.push(frame);
            }
            Update::Control(control) => {
                match &control {
                    HostControl::Window { win, main, .. } => {
                        self.windows.retain(|(old, _)| old != win);
                        self.windows.push((*win, *main));
                    }
                    HostControl::Closed { win } => {
                        self.windows.retain(|(old, _)| old != win);
                        self.frames.retain(|old| old.scene.window != *win);
                    }
                    _ => {}
                }
                self.heard.push(control);
            }
            _ => {}
        }
        Ok(())
    }

    /// Takes messages until `seen` is true.
    pub fn until(&mut self, what: &str, seen: impl Fn(&Self) -> bool) -> Outcome {
        let end = Instant::now() + TIME;
        while !seen(self) {
            let step = if Instant::now() > end {
                Err("too late".into())
            } else {
                self.step()
            };
            if let Err(error) = step {
                let texts = self.texts();
                return Err(format!("{what} did not come ({error}); on screen: {texts:?}").into());
            }
        }
        Ok(())
    }

    /// The answer to a ping that is sent now: all input before it was taken.
    pub fn quiet(&mut self, n: u32) -> Outcome {
        self.send(ClientControl::Ping { n })?;
        self.until("a pong", |client| {
            client.heard.contains(&HostControl::Pong { n })
        })
    }

    pub fn frame(&self, window: u32) -> Option<&Frame> {
        self.frames
            .iter()
            .find(|frame| frame.scene.window == window)
    }

    pub fn texts(&self) -> Vec<String> {
        let lines = self.frames.iter().flat_map(|frame| &frame.notes.lines);
        lines.map(|line| line.text.clone()).collect()
    }

    pub fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|line| line == text)
    }

    pub fn wait_for(&mut self, text: &str) -> Outcome {
        self.until(&format!("{text:?}"), |client| client.shows(text))
    }

    pub fn wait_until_gone(&mut self, text: &str) -> Outcome {
        self.until(&format!("the end of {text:?}"), |client| {
            !client.shows(text)
        })
    }

    /// The middle of a line of text, and its window.
    pub fn place(&self, text: &str) -> Outcome<(u32, f32, f32)> {
        for frame in &self.frames {
            if let Some(line) = frame.notes.lines.iter().find(|line| line.text == text) {
                let middle = |at: u16, size: u16| (f32::from(at) + f32::from(size) / 2.0) / 2.0;
                let (area, window) = (line.area, frame.scene.window);
                return Ok((window, middle(area.x, area.w), middle(area.y, area.h)));
            }
        }
        Err(format!("{text:?} is not on screen: {:?}", self.texts()).into())
    }

    /// What a finger is reported as: a press and its release, nothing more.
    pub fn tap(&mut self, text: &str) -> Outcome {
        let (win, x, y) = self.place(text)?;
        self.tap_at(win, x, y)
    }

    pub fn tap_at(&mut self, win: u32, x: f32, y: f32) -> Outcome {
        self.press(win, x, y)?;
        self.send(ClientControl::Release {
            win,
            x,
            y,
            button: Default::default(),
            clicks: 1,
            mods: Mods::default(),
        })
    }

    pub fn press(&mut self, win: u32, x: f32, y: f32) -> Outcome {
        self.send(ClientControl::Press {
            win,
            x,
            y,
            button: Default::default(),
            clicks: 1,
            mods: Mods::default(),
        })
    }

    pub fn long_press(&mut self, text: &str) -> Outcome {
        let (win, x, y) = self.place(text)?;
        self.send(ClientControl::LongPress { win, x, y })
    }

    pub fn key(&mut self, key: &str, text: Option<&str>, mods: Mods) -> Outcome {
        let win = self.front();
        self.send(ClientControl::KeyDown {
            win,
            key: key.to_owned(),
            text: text.map(str::to_owned),
            repeat: false,
            mods,
        })?;
        self.send(ClientControl::KeyUp {
            win,
            key: key.to_owned(),
            mods,
        })
    }
}
