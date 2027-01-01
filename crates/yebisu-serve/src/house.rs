//! The front door: a private socket, one client at a time, and the thread that
//! leads each of them to the window. Everything but the gallery passes through
//! unchanged.

use std::{
    io::{BufRead, BufReader, Cursor, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use yebisu_scene_wire::{
    ClientControl, ClientMessage, HostControl, MessageType, RawMessage, Strikes, Verdict,
    limits::VERSION, read_message,
};

use crate::{
    Error, Result,
    client::{Client, Greeting, Way},
    contents,
    gallery::Desk,
    log::Log,
    picture::Album,
    places::Places,
    tee::Tee,
    window::{State, Window},
};

const HELLO_TIME: Duration = Duration::from_secs(5);
/// The client pings every 5 seconds.
const SILENCE: Duration = Duration::from_secs(15);
/// A client that takes nothing for so long is gone.
const WRITE_TIME: Duration = Duration::from_secs(15);
/// Longer than Herdr's window takes to end.
pub const END_TIME: Duration = Duration::from_secs(40);
/// Connections that have not yet said what they want.
const MAX_STRANGERS: usize = 32;
const MAX_LINE: u64 = 64 << 10;

pub struct House {
    pub places: Places,
    pub window: Window,
    pub desk: Desk,
    pub album: Album,
    /// herdr-app's version, for the hello of a client that comes before the
    /// window.
    pub herdr: String,
    pub log: Arc<Log>,
    /// Told when someone asks the program to end.
    pub over: SyncSender<()>,
    pub current: Mutex<Option<Arc<Client>>>,
    pub last_id: AtomicU64,
    pub strangers: AtomicUsize,
}

type Input = Tee<BufReader<std::io::Chain<Cursor<Vec<u8>>, UnixStream>>>;

/// Listens for this user only.
pub fn listen(places: &Places) -> Result<UnixListener> {
    let path = places.serve_socket();
    // `serve` holds the lock, so nobody answers there.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

impl House {
    /// Takes connections until the program ends.
    pub fn open(self: &Arc<Self>, listener: &UnixListener) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else {
                // Out of descriptors, for example: do not spin.
                thread::sleep(Duration::from_millis(100));
                continue;
            };
            if self.strangers.fetch_add(1, Ordering::Relaxed) >= MAX_STRANGERS {
                self.strangers.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let house = self.clone();
            let name = "yebisu-read".to_owned();
            let started = thread::Builder::new().name(name).spawn(move || {
                if let Err(error) = house.receive(stream) {
                    house.log.say(format!("a connection ended: {error}"));
                }
            });
            if started.is_err() {
                self.strangers.fetch_sub(1, Ordering::Relaxed);
            }
        }
    }

    fn receive(self: &Arc<Self>, stream: UnixStream) -> Result<()> {
        let known = self.recognize(stream);
        self.strangers.fetch_sub(1, Ordering::Relaxed);
        let Some((client, input)) = known? else {
            return Ok(());
        };
        self.log.say(format!("client {} came", client.id));
        let ended = self.serve(&client, input);
        client.cut();
        let mut current = self.current();
        if current.as_ref().is_some_and(|other| other.id == client.id) {
            *current = None;
        }
        drop(current);
        self.log.say(format!("client {} went", client.id));
        ended
    }

    fn current(&self) -> std::sync::MutexGuard<'_, Option<Arc<Client>>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A client says hello in the wire; a command of this program sends a line.
    fn recognize(&self, mut stream: UnixStream) -> Result<Option<(Arc<Client>, Input)>> {
        stream.set_read_timeout(Some(HELLO_TIME))?;
        stream.set_write_timeout(Some(WRITE_TIME))?;
        let mut head = [0; 3];
        match stream.read(&mut head[..1])? {
            0 => return Ok(None),
            _ => stream.read_exact(&mut head[1..])?,
        }
        let is_line = head[0] == b'{' && head[2] != 0;
        let input = BufReader::new(Cursor::new(head.to_vec()).chain(stream.try_clone()?));
        if is_line {
            self.command(input, stream)?;
            return Ok(None);
        }
        let mut input = Tee::new(input);
        let message = read_message(&mut input)?.ok_or(Error::Hello)?;
        input.kept();
        let ClientMessage::Control(hello) = ClientMessage::read(&message)? else {
            return Err(Error::Hello);
        };
        let greeting = Greeting::new(hello, message.epoch).ok_or(Error::Hello)?;
        stream.set_read_timeout(Some(SILENCE))?;
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        let client = Client::new(id, stream, greeting)?;
        // The newest client wins.
        let before = self.current().replace(client.clone());
        if let Some(before) = before {
            before.send(&HostControl::Error {
                text: "Another client shows the windows now.".to_owned(),
            });
            before.close();
        }
        Ok(Some((client, input)))
    }

    /// `{"serve": "status"}` or `{"serve": "stop"}`.
    fn command(&self, input: impl BufRead, mut stream: UnixStream) -> Result<()> {
        let mut line = Vec::new();
        input.take(MAX_LINE).read_until(b'\n', &mut line)?;
        let asked: Value = serde_json::from_slice(&line)?;
        let asked = asked["serve"].as_str();
        let answer = match asked {
            Some("status") => json!({
                "version": env!("CARGO_PKG_VERSION"),
                "process": std::process::id(),
                "herdr": self.herdr,
                "window": format!("{:?}", self.window.state()),
                // Called as Herdr's own, so it says here whose it is.
                "program": self.places.herdr_program(),
                "client": self.current().is_some(),
            }),
            Some("stop") => {
                let _ = self.over.try_send(());
                json!({"ok": true})
            }
            _ => json!({"error": "no such command"}),
        };
        stream.write_all(format!("{answer}\n").as_bytes())?;
        if asked == Some("stop") {
            // The connection ends with this process, so the asker knows when.
            thread::sleep(END_TIME);
        }
        Ok(())
    }

    fn serve(self: &Arc<Self>, client: &Arc<Client>, input: Input) -> Result<()> {
        self.window.ask();
        let greeting = client.greeting();
        self.album
            .open(client.id, greeting.epoch, greeting.viewport);
        let guide = Guide {
            house: self.clone(),
            client: client.clone(),
        };
        thread::Builder::new()
            .name("yebisu-relay".to_owned())
            .spawn(move || guide.run())?;
        self.read(client, input)
    }

    fn read(&self, client: &Arc<Client>, mut input: Input) -> Result<()> {
        let mut strikes = Strikes::default();
        loop {
            let read = read_message(&mut input);
            let bytes = input.kept();
            let message = match read {
                Ok(Some(message)) => Some(message),
                Ok(None) => return Ok(()),
                Err(error) if error.is_fatal() => return Err(error.into()),
                // The window counts what is broken and ends the link.
                Err(_) => None,
            };
            let known = message.as_ref().map(|message| self.note(client, message));
            match (client.way(), known) {
                (_, Some(Known::Taken)) => {}
                (Way::Window(window), _) => {
                    // A window that just ended is replaced or the link closes.
                    let _ = (&*window).write_all(&bytes);
                }
                (Way::Here, Some(Known::Other(heard))) => self.answer(client, *heard),
                (Way::Here, _) => {
                    if strikes.add(Instant::now()) == Verdict::Close {
                        return Err(Error::Refused("too many broken messages".to_owned()));
                    }
                }
            }
        }
    }

    /// Looks at a message before it passes on.
    fn note(&self, client: &Arc<Client>, message: &RawMessage) -> Known {
        let Ok(heard) = ClientMessage::read(message) else {
            return Known::Broken;
        };
        if let ClientMessage::Control(ClientControl::Gallery { id, ask }) = heard {
            self.desk.ask(client, id, ask);
            return Known::Taken;
        }
        let viewport = match &heard {
            ClientMessage::Control(control) => control.viewport(),
            _ => None,
        };
        if viewport.is_some() || matches!(heard, ClientMessage::Resync(_)) {
            self.album.begin(client.id, message.epoch, viewport);
        }
        client.heard(&heard, message.epoch);
        Known::Other(Box::new(heard))
    }

    /// Answers while no window is there. Taps on an old picture mean nothing.
    fn answer(&self, client: &Client, heard: ClientMessage) {
        match heard {
            ClientMessage::Control(ClientControl::Ping { n }) => {
                client.send(&HostControl::Pong { n });
            }
            ClientMessage::Control(ClientControl::Fetch { id, path, offset }) => {
                client.send(&contents::content(
                    id,
                    &path,
                    offset,
                    &self.places.pictures(),
                ));
            }
            ClientMessage::Control(ClientControl::Resize { .. }) | ClientMessage::Resync(_) => {
                self.show_last(client);
            }
            _ => {}
        }
    }

    /// Shows the last picture. Returns whether there was one that fits.
    fn show_last(&self, client: &Client) -> bool {
        let greeting = client.greeting();
        let picture = self.album.last(greeting.viewport);
        let bytes = picture.and_then(|picture| picture.to_bytes(greeting.epoch).ok());
        let Some(bytes) = bytes else {
            return false;
        };
        client.send_bytes(bytes);
        true
    }
}

enum Known {
    /// Answered here.
    Taken,
    Broken,
    Other(Box<ClientMessage>),
}

/// Leads one client to the window, now or when it is there.
struct Guide {
    house: Arc<House>,
    client: Arc<Client>,
}

impl Guide {
    fn run(self) {
        // A picture of an earlier window ties the client to its frame numbers; it
        // has to dial anew for those of another one.
        let mut has_picture = false;
        let mut has_said_hello = false;
        let mut said = None;
        let mut last = 0;
        loop {
            let window = &self.house.window;
            let state = window.wait(Duration::from_millis(400), |state| match state {
                State::Ready(count) => *count != last,
                State::GivenUp(why) => said.as_ref() != Some(why),
                State::Over => true,
                State::Changing | State::Down => false,
            });
            if self.client.is_closed() {
                return;
            }
            match state {
                State::Ready(count) if count != last && !has_picture => {
                    if let Some(stream) = window.connect() {
                        last = count;
                        has_picture = self.relay(stream, has_said_hello);
                        has_said_hello = true;
                        self.client.lead_here();
                        continue;
                    }
                    // It listened a moment ago, so it ends.
                    thread::sleep(Duration::from_millis(100));
                }
                // It is there again: the client dials anew and sees it.
                State::Ready(count) if count != last => return self.client.close_after_answers(),
                // It hung up on this client and still runs.
                State::Ready(_) => return self.client.close(),
                State::Over => return self.client.close(),
                State::GivenUp(why) if said.as_ref() != Some(&why) => {
                    self.client.send(&HostControl::Error { text: why.clone() });
                    said = Some(why);
                }
                State::GivenUp(_) | State::Changing | State::Down => {}
            }
            if !has_said_hello {
                has_said_hello = true;
                self.client.send(&HostControl::Hello {
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    herdr: self.house.herdr.clone(),
                    wire: VERSION,
                });
                has_picture = self.house.show_last(&self.client);
            }
        }
    }

    /// Passes the window's messages on until it hangs up. Returns whether the
    /// client got a picture.
    fn relay(&self, stream: UnixStream, has_said_hello: bool) -> bool {
        let window = Arc::new(stream);
        let input = window.try_clone();
        let (Ok(input), Ok(())) = (input, self.client.lead_to(&window)) else {
            return false;
        };
        let mut input = Tee::new(BufReader::new(input));
        let mut has_picture = false;
        loop {
            let message = match read_message(&mut input) {
                Ok(Some(message)) => Some(message),
                Ok(None) => return has_picture,
                Err(error) if error.is_fatal() => return has_picture,
                // The client judges it.
                Err(_) => None,
            };
            let bytes = input.kept();
            if let Some(message) = &message {
                self.house.album.see(self.client.id, message);
                // A tile alone uses up its number too.
                has_picture |= message.kind != MessageType::Control;
                if has_said_hello && is_hello(message) {
                    continue;
                }
            }
            self.client.send_bytes(bytes);
        }
    }
}

fn is_hello(message: &RawMessage) -> bool {
    message.kind == MessageType::Control
        && serde_json::from_slice::<HostControl>(&message.body)
            .is_ok_and(|control| matches!(control, HostControl::Hello { .. }))
}
