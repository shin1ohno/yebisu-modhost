//! The request to the window: one JSON line there, one back. See
//! host/remote-window/src/requests.rs, which answers.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{Error, Result};

/// Names of the socket, the first one that is set. The second is the window's
/// own, which its children inherit.
const SOCKETS: [&str; 2] = ["YEBISU_REQUESTS", "YEBISU_REMOTE"];

const TIME: Duration = Duration::from_secs(5);
/// The person is asked before the clipboard leaves the iPad.
const PASTE_TIME: Duration = Duration::from_secs(70);

#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// A URL or an absolute path.
    Open {
        target: String,
        reveal: bool,
    },
    Copy {
        text: String,
        primary: bool,
    },
    /// The contents of a file, a picture for example.
    CopyFile {
        path: String,
        mime: String,
    },
    Paste {
        primary: bool,
    },
    Notify {
        title: String,
        body: String,
        tag: String,
    },
    NotifyEnd {
        tag: String,
    },
    /// Answered when the sound is over.
    Sound {
        name: String,
        seconds: f32,
    },
}

impl Request {
    fn json(&self) -> Value {
        let (what, mut fields) = match self {
            Self::Open { target, reveal } => ("open", json!({"target": target, "reveal": reveal})),
            Self::Copy { text, primary } => ("copy", json!({"text": text, "primary": primary})),
            Self::CopyFile { path, mime } => ("copy_file", json!({"path": path, "mime": mime})),
            Self::Paste { primary } => ("paste", json!({"primary": primary})),
            Self::Notify { title, body, tag } => {
                ("notify", json!({"title": title, "body": body, "tag": tag}))
            }
            Self::NotifyEnd { tag } => ("notify_end", json!({"tag": tag})),
            Self::Sound { name, seconds } => ("sound", json!({"name": name, "seconds": seconds})),
        };
        fields["t"] = json!("request");
        fields["what"] = json!(what);
        fields
    }

    /// How long the answer may take.
    fn time(&self) -> Duration {
        match self {
            Self::Paste { .. } => PASTE_TIME,
            Self::Sound { seconds, .. } => {
                TIME + Duration::try_from_secs_f32(*seconds).unwrap_or_default()
            }
            _ => TIME,
        }
    }
}

pub fn socket() -> Option<PathBuf> {
    let mut paths = SOCKETS.iter().filter_map(std::env::var_os);
    paths.find(|path| !path.is_empty()).map(PathBuf::from)
}

/// The text that came back; only `Paste` has one, and only if the person
/// agreed. An error when nobody is attached.
pub fn ask(request: &Request) -> Result<Option<String>> {
    let path = socket().ok_or(Error::NotAttached)?;
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(request.time()))?;
    stream.set_write_timeout(Some(TIME))?;
    let mut line = request.json().to_string();
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    let answer: Value = serde_json::from_str(&answer)?;
    if answer["ok"] != true {
        return Err(Error::NotAttached);
    }
    Ok(answer["text"].as_str().map(str::to_owned))
}
