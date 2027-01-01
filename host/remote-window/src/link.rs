//! The socket: who is attached, and the two threads of each link. The main
//! thread never waits here. The newest client wins; the one before is told and
//! closed.

use std::{
    io::{BufReader, Cursor, Read, Write},
    net::Shutdown,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use yebisu_scene_wire::{
    ClientControl, ClientMessage, GalleryAnswer, HostControl, Strikes, Verdict, Viewport,
    limits::VERSION, read_message,
};

use crate::{
    Error, Result,
    debug::{Finger, Line, Lines, read_line},
    files,
    outbox::{Outbox, Restart},
    protocol::{Binary, Protocol, Teller},
    requests::{self, Answer, Request, Requests},
};

/// Input that waits for the main thread. A full queue slows the client down.
const EVENTS: usize = 1024;
/// Connections that have not yet said what they want.
const MAX_STRANGERS: usize = 32;
/// Programs of the host that wait for an answer or for the end of a sound.
const MAX_ASKERS: usize = 64;
const HELLO_TIME: Duration = Duration::from_secs(5);
/// A tool that takes nothing for so long is gone.
const WRITE_TIME: Duration = Duration::from_secs(15);
const MAX_LINE: u64 = 1 << 20;

/// What the main thread hears, in order, and from which link.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Event {
    pub link: u64,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum What {
    Attached(Client),
    Resized(Viewport),
    Input(ClientControl),
    Finger(Finger),
    /// A scene would leave at once.
    MayPaint,
    /// Nobody is attached any more.
    Detached,
}

impl Event {
    /// Takes in an event that follows directly, if both together are one: the
    /// last of several moves, the sum of several scroll steps.
    pub fn absorb(&mut self, next: &Self) -> bool {
        use ClientControl::{Move, Scroll};
        if self.link != next.link {
            return false;
        }
        let (What::Input(first), What::Input(second)) = (&mut self.what, &next.what) else {
            return false;
        };
        match (&mut *first, second) {
            (
                Move {
                    win, button, mods, ..
                },
                Move {
                    win: next_win,
                    button: next_button,
                    mods: next_mods,
                    ..
                },
            ) if (*win, *button, *mods) == (*next_win, *next_button, *next_mods) => {
                *first = second.clone();
                true
            }
            (
                Scroll {
                    win,
                    x,
                    y,
                    dx,
                    dy,
                    phase,
                    mods,
                },
                Scroll {
                    win: next_win,
                    x: next_x,
                    y: next_y,
                    dx: next_dx,
                    dy: next_dy,
                    phase: next_phase,
                    mods: next_mods,
                },
            ) if (*win, *phase, *mods) == (*next_win, *next_phase, *next_mods) => {
                (*x, *y) = (*next_x, *next_y);
                (*dx, *dy) = (*dx + next_dx, *dy + next_dy);
                true
            }
            _ => false,
        }
    }
}

/// Who attached, from its hello.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Client {
    pub link: u64,
    pub viewport: Viewport,
    pub dark: bool,
    /// It speaks lines.
    pub is_tool: bool,
}

pub(crate) struct Link {
    pub outbox: Arc<Outbox>,
    pub requests: Arc<Requests>,
    pub events: async_channel::Receiver<Event>,
}

/// What the threads share.
#[derive(Clone)]
struct Door {
    outbox: Arc<Outbox>,
    requests: Arc<Requests>,
    events: async_channel::Sender<Event>,
    last_link: Arc<AtomicU64>,
    strangers: Arc<AtomicUsize>,
    askers: Arc<AtomicUsize>,
}

/// One of a limited number.
struct Place(Arc<AtomicUsize>);

impl Place {
    fn take(count: &Arc<AtomicUsize>, most: usize) -> Option<Self> {
        let place = Self(count.clone());
        (count.fetch_add(1, Ordering::Relaxed) < most).then_some(place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Link {
    /// Listens on `path`, readable by this user only. The new socket takes the
    /// name in one step, also from a process that is about to end.
    pub fn listen(path: &Path) -> Result<Self> {
        let failed = |source| Error::Listen {
            path: path.to_owned(),
            source,
        };
        // Not longer than most names, because a path of a socket may have only
        // 103 bytes on macOS and 107 on Linux.
        let fresh = path.with_file_name(format!(".{}", std::process::id()));
        let _ = std::fs::remove_file(&fresh);
        let listener = UnixListener::bind(&fresh).map_err(failed)?;
        let private = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&fresh, private).map_err(failed)?;
        std::fs::rename(&fresh, path).map_err(failed)?;

        let absolute = std::path::absolute(path).map_err(failed)?;
        let (events, inbox) = async_channel::bounded(EVENTS);
        let outbox = Arc::new(Outbox::default());
        let requests = Arc::new(Requests::new(outbox.clone(), &absolute));
        let door = Door {
            outbox: outbox.clone(),
            requests: requests.clone(),
            events,
            last_link: Arc::default(),
            strangers: Arc::default(),
            askers: Arc::default(),
        };
        spawn("yebisu-listen", move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => door.receive(stream),
                    // Out of descriptors, for example: do not spin.
                    Err(_) => thread::sleep(Duration::from_millis(100)),
                }
            }
        })?;
        Ok(Self {
            outbox,
            requests,
            events: inbox,
        })
    }
}

fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> Result<()> {
    thread::Builder::new().name(name.to_owned()).spawn(run)?;
    Ok(())
}

/// The stream with the bytes that were read to tell the protocols apart.
type Stream = BufReader<std::io::Chain<Cursor<Vec<u8>>, UnixStream>>;

impl Door {
    fn receive(&self, stream: UnixStream) {
        let Some(place) = Place::take(&self.strangers, MAX_STRANGERS) else {
            return;
        };
        let door = self.clone();
        let started = spawn("yebisu-read", move || {
            let visitor = door.recognize(stream);
            drop(place);
            let ended = visitor.and_then(|visitor| match visitor {
                Visitor::Client(client) => client.run(&door),
                Visitor::Program(request, stream) => door.answer(request, stream),
                Visitor::Nobody => Ok(()),
            });
            if let Err(error) = ended {
                log::info!("remote window: a link ended: {error}");
            }
        });
        if let Err(error) = started {
            log::warn!("remote window: cannot start a thread: {error}");
        }
    }

    fn answer(&self, request: Request, mut stream: UnixStream) -> Result<()> {
        let answer = match Place::take(&self.askers, MAX_ASKERS) {
            Some(_place) => self.requests.answer(request, &stream),
            None => Answer::default(),
        };
        let mut line = serde_json::to_vec(&answer)?;
        line.push(b'\n');
        Ok(stream.write_all(&line)?)
    }

    /// Finds out who is there.
    fn recognize(&self, mut stream: UnixStream) -> Result<Visitor> {
        stream.set_read_timeout(Some(HELLO_TIME))?;
        stream.set_write_timeout(Some(WRITE_TIME))?;
        let Some(head) = read_head(&mut stream)? else {
            return Ok(Visitor::Nobody);
        };
        let lines = head.starts_with(b"{") && head.get(2) != Some(&0);
        let input = BufReader::new(Cursor::new(head).chain(stream.try_clone()?));
        if lines {
            recognize_lines(stream, input)
        } else {
            recognize_binary(stream, input)
        }
    }
}

fn recognize_binary(stream: UnixStream, mut input: Stream) -> Result<Visitor> {
    let message = read_message(&mut input)?.ok_or(Error::Hello)?;
    let ClientMessage::Control(hello @ ClientControl::Hello { dark, .. }) =
        ClientMessage::read(&message)?
    else {
        return Err(Error::Hello);
    };
    let viewport = hello.viewport().ok_or(Error::Hello)?;
    let epoch = message.epoch;
    let protocol = Binary::new(Restart { epoch, viewport })?;
    Ok(Visitor::Client(Known {
        protocol: Box::new(protocol),
        input,
        stream,
        viewport,
        dark,
        speech: Speech::Binary { epoch },
    }))
}

fn recognize_lines(stream: UnixStream, mut input: Stream) -> Result<Visitor> {
    let Some(line) = next_line(&mut input)? else {
        return Ok(Visitor::Nobody);
    };
    if let Some(request) = requests::read_request(&line) {
        return Ok(Visitor::Program(request?, stream));
    }
    let Line::Size {
        viewport,
        dark,
        notes,
    } = read_line(&line)?
    else {
        return Err(Error::Hello);
    };
    Ok(Visitor::Client(Known {
        protocol: Box::new(Lines::new(viewport, notes.unwrap_or(false))?),
        input,
        stream,
        viewport,
        dark: dark.unwrap_or(true),
        speech: Speech::Lines,
    }))
}

/// The first bytes, enough to tell the protocols apart: the length of a hello
/// may also start with `{`, but then its third byte is zero, and JSON has none.
fn read_head(stream: &mut UnixStream) -> Result<Option<Vec<u8>>> {
    let mut head = Vec::new();
    while head.is_empty() || (head.starts_with(b"{") && head.len() < 3) {
        let mut byte = [0];
        if stream.read(&mut byte)? == 0 {
            return Ok(None);
        }
        head.extend(byte);
    }
    Ok(Some(head))
}

/// How the client speaks.
enum Speech {
    Binary { epoch: u32 },
    Lines,
}

enum Visitor {
    Client(Known),
    /// A program of the host.
    Program(Request, UnixStream),
    Nobody,
}

/// A client that said hello.
struct Known {
    protocol: Box<dyn Protocol>,
    input: Stream,
    stream: UnixStream,
    viewport: Viewport,
    dark: bool,
    speech: Speech,
}

impl Known {
    /// Takes the place of the client before and reads until the end.
    fn run(self, door: &Door) -> Result<()> {
        let link = door.last_link.fetch_add(1, Ordering::Relaxed) + 1;
        let is_tool = matches!(self.speech, Speech::Lines);
        // At the other end is a program of this computer, which the system
        // reports when it ends. Whether the person's device is still there only
        // `serve` can tell: it knows what the line takes.
        self.stream.set_read_timeout(None)?;
        self.stream
            .set_write_timeout(is_tool.then_some(WRITE_TIME))?;
        let hello = HostControl::Hello {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            herdr: option_env!("YEBISU_HERDR_VERSION")
                .unwrap_or_default()
                .to_owned(),
            wire: VERSION,
        };
        door.outbox.open(link, hello);
        door.requests.forget();
        door.requests.serve_tool(is_tool);
        let attached = What::Attached(Client {
            link,
            viewport: self.viewport,
            dark: self.dark,
            is_tool,
        });
        let mut reader = Reader {
            door: door.clone(),
            link,
            strikes: Strikes::default(),
        };
        reader.tell(attached);
        let writer = Writer {
            outbox: door.outbox.clone(),
            events: door.events.clone(),
            link,
            stream: self.stream.try_clone()?,
        };
        let teller = Teller::new(self.protocol, self.viewport);
        let ended = spawn("yebisu-write", move || writer.run(teller));
        let ended = ended.and_then(|()| match self.speech {
            Speech::Binary { epoch } => reader.read_binary(self.input, epoch, self.viewport),
            Speech::Lines => reader.read_lines(self.input, self.viewport),
        });
        if door.outbox.close(link) {
            door.requests.forget();
            reader.tell(What::Detached);
        }
        // The writer says goodbye if there is still someone to hear it.
        ended
    }
}

/// One line without its end; `None` at the end of the stream.
fn next_line(input: &mut Stream) -> Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    std::io::BufRead::read_until(&mut Read::take(input, MAX_LINE), b'\n', &mut line)?;
    match line.pop() {
        None => Ok(None),
        Some(b'\n') => Ok(Some(line)),
        Some(_) if line.len() as u64 + 1 >= MAX_LINE => Err(Error::Line(MAX_LINE)),
        Some(_) => Ok(None),
    }
}

struct Reader {
    door: Door,
    link: u64,
    strikes: Strikes,
}

impl Reader {
    /// Blocks while the main thread is behind: input is never dropped.
    fn tell(&self, what: What) {
        let link = self.link;
        let _ = self.door.events.send_blocking(Event { link, what });
    }

    /// A broken message costs itself; the third in a minute ends the link.
    fn strike(&mut self, error: Error) -> Result<()> {
        log::warn!("remote window: a message of the client is refused: {error}");
        match self.strikes.add(Instant::now()) {
            Verdict::Resync => Ok(()),
            Verdict::Close => Err(Error::Strikes),
        }
    }

    fn read_binary(&mut self, mut input: Stream, epoch: u32, viewport: Viewport) -> Result<()> {
        let mut now = Restart { epoch, viewport };
        loop {
            let message = match read_message(&mut input) {
                Ok(Some(message)) => message,
                Ok(None) => return Ok(()),
                Err(error) if error.is_fatal() => return Err(error.into()),
                Err(error) => {
                    self.strike(error.into())?;
                    continue;
                }
            };
            if self.door.outbox.link() != self.link {
                return Ok(());
            }
            let taken = ClientMessage::read(&message)
                .map_err(Error::from)
                .and_then(|read| self.take(read, message.epoch, &mut now));
            if let Err(error) = taken {
                self.strike(error)?;
            }
        }
    }

    fn take(&mut self, message: ClientMessage, epoch: u32, now: &mut Restart) -> Result<()> {
        let viewport = match message {
            ClientMessage::Ack(frame) => {
                self.door.outbox.acknowledge(self.link, epoch, frame);
                return Ok(());
            }
            ClientMessage::Resync(reason) => {
                log::warn!("remote window: the client starts over: {reason:?}");
                now.viewport
            }
            ClientMessage::Control(control) => match control.viewport() {
                Some(viewport) => viewport,
                None => {
                    self.control(control);
                    return Ok(());
                }
            },
        };
        if epoch <= now.epoch {
            return Err(Error::Epoch {
                got: epoch,
                last: now.epoch,
            });
        }
        let changed = viewport != now.viewport;
        *now = Restart { epoch, viewport };
        self.door.outbox.restart(self.link, *now);
        if changed {
            self.tell(What::Resized(viewport));
        }
        Ok(())
    }

    fn read_lines(&mut self, mut input: Stream, viewport: Viewport) -> Result<()> {
        let mut now = Restart { epoch: 1, viewport };
        while let Some(line) = next_line(&mut input)? {
            if self.door.outbox.link() != self.link {
                return Ok(());
            }
            match read_line(&line) {
                Ok(Line::Controls(controls)) => {
                    for control in controls {
                        self.control(control);
                    }
                }
                Ok(Line::Finger(finger)) => self.tell(What::Finger(finger)),
                Ok(Line::Size { viewport, dark, .. }) => {
                    if viewport != now.viewport {
                        now = Restart {
                            epoch: now.epoch + 1,
                            viewport,
                        };
                        self.door.outbox.restart(self.link, now);
                        self.tell(What::Resized(viewport));
                    }
                    if let Some(dark) = dark {
                        self.tell(What::Input(ClientControl::Appearance {
                            dark,
                            reduce_motion: false,
                        }));
                    }
                }
                Err(error) => self.strike(error)?,
            }
        }
        Ok(())
    }

    /// What needs no window is answered here.
    fn control(&mut self, control: ClientControl) {
        match control {
            ClientControl::Ping { n } => self.door.outbox.post(HostControl::Pong { n }),
            ClientControl::Clipboard { id, text } => self.door.requests.pasted(id, text),
            ClientControl::Fetch { id, path, offset } => {
                self.door.outbox.post(files::content(id, &path, offset));
            }
            ClientControl::Gallery { id, .. } => self.door.outbox.post(HostControl::Gallery {
                id,
                answer: GalleryAnswer::Failed {
                    text: "This link shows windows only.".to_owned(),
                },
            }),
            ClientControl::Unknown => {}
            control => self.tell(What::Input(control)),
        }
    }
}

struct Writer {
    outbox: Arc<Outbox>,
    events: async_channel::Sender<Event>,
    link: u64,
    stream: UnixStream,
}

impl Writer {
    fn run(mut self, mut teller: Teller) {
        if let Err(error) = self.write(&mut teller) {
            log::info!("remote window: cannot write to the client: {error}");
        } else if ![0, self.link].contains(&self.outbox.link()) {
            let text = "Another client shows the windows now.".to_owned();
            let mut bytes = Vec::new();
            let goodbye = HostControl::Error { text };
            if teller.protocol.control(&goodbye, &mut bytes).is_ok() {
                let _ = self.stream.write_all(&bytes);
            }
        }
        // Ends the reader, which cleans up if this link is still the one.
        let _ = self.stream.shutdown(Shutdown::Both);
    }

    fn write(&mut self, teller: &mut Teller) -> Result<()> {
        let may_paint = || {
            let _ = self.events.try_send(Event {
                link: self.link,
                what: What::MayPaint,
            });
        };
        while let Some(work) = self.outbox.take(self.link, teller.is_ready(), may_paint) {
            let mut bytes = Vec::new();
            teller.tell(work, &mut bytes)?;
            self.stream.write_all(&bytes)?;
            teller.protocol.written()?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
