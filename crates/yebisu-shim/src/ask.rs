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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// A URL or an absolute path.
    Open {
        target: String,
        reveal: bool,
    },
    Copy {
        text: String,
    },
    Paste,
    Notify {
        title: String,
        body: String,
        tag: String,
    },
    Sound {
        name: String,
    },
}

impl Request {
    fn json(&self) -> Value {
        match self {
            Self::Open { target, reveal } => {
                json!({"t": "request", "what": "open", "target": target, "reveal": reveal})
            }
            Self::Copy { text } => json!({"t": "request", "what": "copy", "text": text}),
            Self::Paste => json!({"t": "request", "what": "paste"}),
            Self::Notify { title, body, tag } => json!({
                "t": "request", "what": "notify", "title": title, "body": body, "tag": tag,
            }),
            Self::Sound { name } => json!({"t": "request", "what": "sound", "name": name}),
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
    let time = match request {
        Request::Paste => PASTE_TIME,
        _ => TIME,
    };
    stream.set_read_timeout(Some(time))?;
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
