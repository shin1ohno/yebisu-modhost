//! Commands to the running herdr-app, over its own control socket: one JSON line
//! each way, as `herdr-app do` and `herdr-app status` send them.

use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use serde_json::{Map, Value, json};

use crate::{Error, Result};

/// The app itself gives up after 5 s, after 45 s for commands that start
/// terminals.
const PATIENCE: Duration = Duration::from_secs(50);
const MOST_BYTES: u64 = 8 << 20;

#[derive(Clone, Debug)]
pub struct Herdr {
    socket: PathBuf,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub layout: String,
    /// The mods of the open overlays, the lowest first.
    pub overlays: Vec<String>,
    pub errors: Vec<String>,
}

impl Herdr {
    pub fn new(socket: PathBuf) -> Self {
        Self { socket }
    }

    fn ask(&self, request: &Value, patience: Duration) -> Result<Value> {
        let mut stream = UnixStream::connect(&self.socket).map_err(|_| Error::NoWindow)?;
        stream.set_read_timeout(Some(patience))?;
        stream.set_write_timeout(Some(patience))?;
        stream.write_all(format!("{request}\n").as_bytes())?;
        let mut line = Vec::new();
        BufReader::new(stream.take(MOST_BYTES)).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Err(Error::NoWindow);
        }
        let answer: Value = serde_json::from_slice(&line)?;
        match answer.get("error") {
            Some(Value::String(why)) => Err(Error::Herdr(why.clone())),
            Some(why) => Err(Error::Herdr(why.to_string())),
            None => Ok(answer),
        }
    }

    pub fn run(&self, command: &str, args: &Map<String, Value>) -> Result<Value> {
        self.ask(&json!({"do": command, "args": args}), PATIENCE)
    }

    pub fn shown(&self) -> Result<Shown> {
        let answer = self.ask(&json!({"status": true}), Duration::from_secs(8))?;
        let words = |key: &str| -> Vec<String> {
            let all = answer[key].as_array().into_iter().flatten();
            all.filter_map(|word| Some(word.as_str()?.to_owned()))
                .collect()
        };
        Ok(Shown {
            layout: answer["layout"].as_str().unwrap_or_default().to_owned(),
            overlays: words("overlays"),
            errors: words("errors"),
        })
    }

    /// Asks it to save everything and end.
    pub fn quit(&self) -> Result<()> {
        self.ask(&json!({"do": "app.quit"}), Duration::from_secs(3))
            .map(drop)
    }
}

#[cfg(test)]
#[path = "herdr_tests.rs"]
mod tests;
