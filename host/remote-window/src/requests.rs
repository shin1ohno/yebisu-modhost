//! Requests of other programs on the host: the shims that stand in for `open`,
//! `pbcopy`, `notify-send` and the like connect to the same socket, send one
//! JSON line and get one back.
//!
//! `{"t": "request", "what": ...}` with
//!
//! - `open {target, reveal}`: a URL or an absolute path;
//! - `copy {text, primary}`, `copy_file {path, mime}`, `paste {primary}`: X11's
//!   primary selection is not the iPad's, it stays on the host;
//! - `notify {title, body, tag}`, `notify_end {tag}`;
//! - `sound {name, seconds}`: answered when the sound is over. A caller that
//!   hangs up earlier stops it.
//!
//! The answer is `{"ok": true}`, with `text` for `paste` unless the person
//! refused, or `{"ok": false}` when nobody is attached: the caller then runs
//! the real program. A notification is also kept for the next client.

use std::{
    collections::HashMap,
    ffi::OsString,
    fs::OpenOptions,
    io::{Read, Write},
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant, SystemTime},
};

use gpui::ClipboardItem;
use serde::{Deserialize, Serialize};
use yebisu_scene_wire::{HostControl, limits::MAX_CONTROL_MESSAGE};

use crate::{Result, campaign, outbox::Outbox};

/// The person is asked before the clipboard is read.
const PASTE_TIME: Duration = Duration::from_secs(60);
const MAX_SOUND: Duration = Duration::from_secs(3600);
/// JSON of a copied text; the rest of the message fits beside it.
const MAX_COPIED: usize = MAX_CONTROL_MESSAGE / 8 * 7;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub(crate) enum Request {
    Open {
        target: String,
        #[serde(default)]
        reveal: bool,
    },
    Copy {
        text: String,
        #[serde(default)]
        primary: bool,
    },
    CopyFile {
        path: String,
        mime: String,
    },
    Paste {
        #[serde(default)]
        primary: bool,
    },
    Notify {
        #[serde(default)]
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        tag: String,
    },
    NotifyEnd {
        tag: String,
    },
    Sound {
        name: String,
        #[serde(default)]
        seconds: f32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Answer {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// `None` when the line is something else.
pub(crate) fn read_request(line: &[u8]) -> Option<Result<Request>> {
    let value: serde_json::Value = serde_json::from_slice(line).ok()?;
    if value["t"] != "request" {
        return None;
    }
    Some(serde_json::from_value(value).map_err(Into::into))
}

/// Questions to the client that wait for an answer, and the host's clipboard,
/// which GPUI has to be able to read at once.
pub(crate) struct Requests {
    outbox: Arc<Outbox>,
    /// Where a copied text goes that no message can carry.
    long_copy: PathBuf,
    /// With the time it was copied.
    clipboard: Mutex<Option<(ClipboardItem, SystemTime)>>,
    primary: Mutex<Option<ClipboardItem>>,
    questions: Mutex<Questions>,
    /// The client is a tool, which may have a clipboard of its own.
    is_tool: AtomicBool,
}

#[derive(Default)]
struct Questions {
    last: u32,
    open: HashMap<u32, SyncSender<Option<String>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Requests {
    /// Keeps its file beside the socket, where only this user looks.
    pub fn new(outbox: Arc<Outbox>, socket: &Path) -> Self {
        let mut long_copy = socket.as_os_str().to_owned();
        long_copy.push(".copied");
        Self {
            outbox,
            long_copy: long_copy.into(),
            clipboard: Mutex::default(),
            primary: Mutex::default(),
            questions: Mutex::default(),
            is_tool: AtomicBool::default(),
        }
    }

    /// Whether the client that attaches is a tool.
    pub fn serve_tool(&self, is_tool: bool) {
        self.is_tool.store(is_tool, Ordering::Relaxed);
    }

    pub fn clipboard(&self) -> Option<ClipboardItem> {
        let own = lock(&self.clipboard);
        let own = own.as_ref().map(|(item, at)| (item, *at));
        let file = self.is_tool.load(Ordering::Relaxed);
        let file = file.then(campaign::clipboard_file).flatten();
        let newer = file.and_then(|file| campaign::newer_clipboard(&file, own));
        newer.or_else(|| own.map(|(item, _)| item.clone()))
    }

    fn keep(&self, item: ClipboardItem) {
        *lock(&self.clipboard) = Some((item, SystemTime::now()));
    }

    /// Something on the host was copied.
    pub fn copy(&self, item: ClipboardItem) {
        if let Some(text) = item.text() {
            self.send_copy(text);
        }
        self.keep(item);
    }

    fn send_copy(&self, text: String) {
        let json = serde_json::to_string(&text).map_or(0, |json| json.len());
        if json <= MAX_COPIED || !self.outbox.is_attached() {
            self.outbox.post(HostControl::ClipboardWrite { text });
            return;
        }
        // The client fetches it in parts, like a picture.
        match replace(&self.long_copy, text.as_bytes()) {
            Ok(()) => self.outbox.post(HostControl::ClipboardFile {
                path: self.long_copy.to_string_lossy().into_owned(),
                mime: "text/plain".to_owned(),
            }),
            Err(error) => log::warn!("remote window: a long copy was lost: {error}"),
        }
    }

    pub fn primary(&self) -> Option<ClipboardItem> {
        lock(&self.primary).clone()
    }

    pub fn select(&self, item: ClipboardItem) {
        *lock(&self.primary) = Some(item);
    }

    /// The client's clipboard, as far as the person let it out.
    pub fn take_over(&self, text: &str) {
        self.keep(ClipboardItem::new_string(text.to_owned()));
    }

    /// The answer to a question.
    pub fn pasted(&self, id: u32, text: Option<String>) {
        if let Some(text) = &text {
            self.take_over(text);
        }
        if let Some(question) = lock(&self.questions).open.remove(&id) {
            let _ = question.try_send(text);
        }
    }

    /// Nobody will answer any more.
    pub fn forget(&self) {
        lock(&self.questions).open.clear();
    }

    /// Asks the client for its clipboard and waits, so never call this on the
    /// main thread. `None` when nobody can answer.
    fn ask_for_clipboard(&self) -> Option<Option<String>> {
        let (question, answer) = sync_channel(1);
        let id = {
            let mut questions = lock(&self.questions);
            questions.last = questions.last.wrapping_add(1);
            let id = questions.last;
            questions.open.insert(id, question);
            id
        };
        self.outbox.post(HostControl::ClipboardRead { id });
        // Asked after the question is in place, so a link that ends now is seen.
        let answer = if self.outbox.is_attached() {
            answer.recv_timeout(PASTE_TIME)
        } else {
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        };
        lock(&self.questions).open.remove(&id);
        match answer {
            Ok(text) => Some(text),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Some(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Answers a program. Blocks until the person has answered or the sound is
    /// over, at the latest when `caller` hangs up.
    pub fn answer(&self, request: Request, caller: &UnixStream) -> Answer {
        let done = Answer {
            ok: true,
            text: None,
        };
        if !self.outbox.is_attached() {
            // The real program tells whoever sits at the host, if it can. The next
            // client hears of it all the same.
            match request {
                Request::Notify { title, body, tag } => {
                    self.outbox.post(HostControl::Notify { tag, title, body });
                }
                Request::NotifyEnd { tag } => self.outbox.post(HostControl::NotifyEnd { tag }),
                _ => {}
            }
            return Answer::default();
        }
        let control = match request {
            Request::Open { target, reveal } => open(target, reveal),
            Request::Copy { text, primary } => {
                let item = ClipboardItem::new_string(text);
                if primary {
                    self.select(item);
                } else {
                    self.copy(item);
                }
                return done;
            }
            Request::CopyFile { path, mime } => {
                // For the app too: a terminal pastes pictures.
                if let Some(item) = campaign::picture(Path::new(&path), &mime) {
                    self.keep(item);
                }
                HostControl::ClipboardFile { path, mime }
            }
            Request::Paste { primary: true } => {
                let text = self.primary().and_then(|item| item.text());
                return Answer { ok: true, text };
            }
            Request::Paste { primary: false } => {
                return match self.ask_for_clipboard() {
                    Some(text) => Answer { ok: true, text },
                    None => Answer::default(),
                };
            }
            Request::Notify { title, body, tag } => HostControl::Notify { tag, title, body },
            Request::NotifyEnd { tag } => HostControl::NotifyEnd { tag },
            Request::Sound { name, seconds } => {
                self.outbox.post(HostControl::Sound { name: name.clone() });
                if hangs_up(caller, seconds) {
                    self.outbox.post(HostControl::SoundEnd { name });
                }
                return done;
            }
        };
        self.outbox.post(control);
        done
    }
}

/// Writes a file that only this user can read, in one step.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut fresh = OsString::from(path);
    fresh.push(".new");
    let _ = std::fs::remove_file(&fresh);
    let mut options = OpenOptions::new();
    let options = options.write(true).create_new(true).mode(0o600);
    options.open(&fresh)?.write_all(bytes)?;
    std::fs::rename(&fresh, path)
}

/// Waits for so long; true when the other side has gone before.
fn hangs_up(mut caller: &UnixStream, seconds: f32) -> bool {
    let time = Duration::try_from_secs_f32(seconds).unwrap_or_default();
    let end = Instant::now() + time.min(MAX_SOUND);
    loop {
        let rest = end.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            return false;
        }
        // It has nothing more to say, so this ends with the time or with it.
        let waits = caller.set_read_timeout(Some(rest));
        match waits.and_then(|()| caller.read(&mut [0; 64])) {
            Ok(0) => return true,
            Err(error) if !is_timeout(&error) => return true,
            _ => {}
        }
    }
}

fn is_timeout(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
    [Interrupted, TimedOut, WouldBlock].contains(&error.kind())
}

/// A place in the host's files, or anything else as a URL. What the client may
/// open is the client's decision.
pub(crate) fn open(target: String, reveal: bool) -> HostControl {
    let path = if target.starts_with('/') {
        Some(target.clone())
    } else {
        local_path(&target)
    };
    let Some(mut path) = path else {
        return HostControl::OpenUrl { url: target };
    };
    // The client cannot look whether it is a folder.
    if !reveal && !path.ends_with('/') && Path::new(&path).is_dir() {
        path.push('/');
    }
    HostControl::OpenFile { path, reveal }
}

/// Of a `file` address of this computer. One that is not UTF-8 stays an address.
fn local_path(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("file") {
        return None;
    }
    let (host, path) = rest.split_at(rest.find('/')?);
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let path = path.split(['?', '#']).next()?.as_bytes();
    let mut bytes = Vec::with_capacity(path.len());
    let mut at = 0;
    while let Some(byte) = path.get(at) {
        let digits = path.get(at + 1..at + 3).filter(|_| *byte == b'%');
        let digits = digits.and_then(|digits| std::str::from_utf8(digits).ok());
        let encoded = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(encoded.unwrap_or(*byte));
        at += if encoded.is_some() { 3 } else { 1 };
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
#[path = "requests_tests.rs"]
mod tests;
