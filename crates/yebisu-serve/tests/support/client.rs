//! A client of the wire at the other end of a command's standard input and
//! output, as yebisu is over SSH. It knows what is on the screen by the notes of
//! each picture, and taps with a finger.

use std::{
    collections::BTreeMap,
    error::Error,
    io::{BufReader, Write},
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    thread,
    time::{Duration, Instant},
};

use yebisu_scene_wire::{
    ClientControl, ClientMessage, Frame, FrameDecoder, GalleryAnswer, GalleryAsk, HostControl,
    RawMessage, Update, Viewport, read_message,
};

pub type Test<T = ()> = Result<T, Box<dyn Error>>;

pub const SIZE: Viewport = Viewport {
    width: 1194,
    height: 834,
    scale: 1.0,
};

/// The client of yebisu pings every 5 seconds.
const PING: Duration = Duration::from_secs(4);
/// How long one step may take before a test fails.
pub const STEP: Duration = Duration::from_secs(60);

pub struct Client {
    child: Child,
    input: Option<ChildStdin>,
    messages: Receiver<RawMessage>,
    decoder: FrameDecoder,
    /// The newest picture of each open window; the last one lies on top.
    pub pictures: BTreeMap<u32, Frame>,
    pub is_over: bool,
    /// Keeps to itself which pictures it has, as one that has not painted yet.
    pub is_slow: bool,
    unsaid: Vec<u8>,
    /// Everything that was no picture and no answer.
    pub heard: Vec<HostControl>,
    answers: Vec<(u32, GalleryAnswer)>,
    last_id: u32,
    pinged: Instant,
}

impl Client {
    /// Runs the command and says hello.
    pub fn attach(mut command: Command, epoch: u32) -> Test<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take();
        let output = child.stdout.take().ok_or("no output")?;
        let (send, messages) = sync_channel(256);
        thread::spawn(move || {
            let mut from = BufReader::new(output);
            while let Ok(Some(message)) = read_message(&mut from) {
                if send.send(message).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            input,
            messages,
            decoder: FrameDecoder::starting_at(epoch, SIZE)?,
            pictures: BTreeMap::new(),
            is_over: false,
            is_slow: false,
            unsaid: Vec::new(),
            heard: Vec::new(),
            answers: Vec::new(),
            last_id: 0,
            pinged: Instant::now(),
        };
        client.send(ClientControl::Hello {
            version: "test".to_owned(),
            width: SIZE.width,
            height: SIZE.height,
            scale: SIZE.scale,
            dark: true,
            locale: "ja-JP".to_owned(),
            reduce_motion: true,
        })?;
        Ok(client)
    }

    pub fn resize(&mut self, width: u16) -> Test {
        let size = Viewport { width, ..SIZE };
        self.decoder.begin(size)?;
        self.send(ClientControl::Resize {
            width,
            height: size.height,
            scale: size.scale,
        })
    }

    pub fn send(&mut self, control: ClientControl) -> Test {
        let bytes = ClientMessage::Control(control).to_bytes(self.decoder.epoch())?;
        self.send_bytes(&bytes)
    }

    fn send_bytes(&mut self, bytes: &[u8]) -> Test {
        let input = self.input.as_mut().ok_or("the input is closed")?;
        input.write_all(bytes)?;
        Ok(input.flush()?)
    }

    /// Has painted the last picture at last.
    pub fn catch_up(&mut self) -> Test {
        self.is_slow = false;
        let bytes = std::mem::take(&mut self.unsaid);
        self.send_bytes(&bytes)
    }

    /// Takes in what comes until `is` holds.
    pub fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) -> Test {
        let start = Instant::now();
        while !is(self) {
            if self.is_over {
                return Err(format!("the stream ended before {what}: {}", self.state()).into());
            }
            if start.elapsed() > STEP {
                return Err(format!("not in time: {what}: {}", self.state()).into());
            }
            self.step()?;
        }
        Ok(())
    }

    fn state(&self) -> String {
        format!("texts {:?}, heard {:?}", self.texts(), self.heard)
    }

    fn step(&mut self) -> Test {
        if self.pinged.elapsed() > PING {
            self.pinged = Instant::now();
            // A stream that just ended is seen below.
            let _ = self.send(ClientControl::Ping { n: 1 });
        }
        let message = match self.messages.recv_timeout(Duration::from_millis(100)) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => return Ok(()),
            Err(RecvTimeoutError::Disconnected) => {
                self.is_over = true;
                return Ok(());
            }
        };
        match self.decoder.apply(&message)? {
            Update::Frame(frame) => {
                let bytes = self.decoder.acknowledgement(&frame)?;
                if self.is_slow {
                    self.unsaid = bytes;
                } else {
                    let _ = self.send_bytes(&bytes);
                }
                self.pictures.insert(frame.scene.window, frame);
            }
            Update::Control(HostControl::Gallery { id, answer }) => self.answers.push((id, answer)),
            Update::Control(HostControl::Pong { .. }) => {}
            Update::Control(control) => {
                if let HostControl::Closed { win } = control {
                    self.pictures.remove(&win);
                }
                self.heard.push(control);
            }
            Update::None | Update::Tiles(_) | Update::Paths(_) | Update::Dropped { .. } => {}
        }
        Ok(())
    }

    /// Takes in what comes for a while.
    pub fn watch(&mut self, time: Duration) -> Test {
        let start = Instant::now();
        while start.elapsed() < time && !self.is_over {
            self.step()?;
        }
        Ok(())
    }

    /// The texts on the screen.
    pub fn texts(&self) -> Vec<&str> {
        let pictures = self.pictures.values();
        pictures
            .flat_map(|frame| frame.notes.lines.iter())
            .map(|line| line.text.as_str())
            .collect()
    }

    pub fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|line| line.contains(text))
    }

    pub fn until_text(&mut self, text: &str) -> Test {
        self.until(text, |client| client.shows(text))
    }

    /// Taps the middle of the topmost line that has this text.
    pub fn tap(&mut self, text: &str) -> Test {
        let found = self.pictures.iter().rev().find_map(|(window, frame)| {
            let mut lines = frame.notes.lines.iter().rev();
            let line = lines.find(|line| line.text.contains(text))?;
            Some((*window, line.area, frame.scene.scale))
        });
        let (win, area, scale) = found.ok_or_else(|| format!("no {text}: {}", self.state()))?;
        let middle = |from: u16, length: u16| (f32::from(from) + f32::from(length) / 2.0) / scale;
        let (x, y) = (middle(area.x, area.w), middle(area.y, area.h));
        self.tap_at(win, x, y)
    }

    pub fn tap_at(&mut self, win: u32, x: f32, y: f32) -> Test {
        let (button, clicks, mods) = Default::default();
        let clicks = u8::max(clicks, 1);
        self.send(ClientControl::Press {
            win,
            x,
            y,
            button,
            clicks,
            mods,
        })?;
        self.send(ClientControl::Release {
            win,
            x,
            y,
            button,
            clicks,
            mods,
        })
    }

    /// Asks the gallery and waits for the last answer. Returns the texts of
    /// `progress` too.
    pub fn gallery(&mut self, ask: GalleryAsk) -> Test<(GalleryAnswer, Vec<String>)> {
        self.last_id += 1;
        let id = self.last_id;
        let what = format!("an answer to {ask:?}");
        self.send(ClientControl::Gallery { id, ask })?;
        let is_last = |answer: &GalleryAnswer| !matches!(answer, GalleryAnswer::Progress { .. });
        let has_answer = |client: &Self| {
            let mut answers = client.answers.iter();
            answers.any(|(of, answer)| *of == id && is_last(answer))
        };
        self.until(&what, has_answer)?;
        let mut progress = Vec::new();
        let mut last = None;
        for (_, answer) in self.answers.drain(..).filter(|(of, _)| *of == id) {
            match answer {
                GalleryAnswer::Progress { text } => progress.push(text),
                answer => last = Some(answer),
            }
        }
        Ok((last.ok_or("no answer")?, progress))
    }

    /// Hangs up and waits for the command.
    pub fn leave(mut self) -> Test<ExitStatus> {
        self.input = None;
        while self.messages.recv_timeout(STEP).is_ok() {}
        Ok(self.child.wait()?)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
