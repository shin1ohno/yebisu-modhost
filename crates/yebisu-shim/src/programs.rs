//! What each program's arguments ask for. Only what mods use is understood;
//! anything else is left to the real program.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::{Error, Result, ask::Request, clipboard, osascript, sound};

/// The names this program is installed under.
#[cfg_attr(not(test), allow(dead_code))]
pub const NAMES: [&str; 14] = [
    "afplay",
    "aplay",
    "notify-send",
    "open",
    "osascript",
    "paplay",
    "pbcopy",
    "pbpaste",
    "terminal-notifier",
    "wl-copy",
    "wl-paste",
    "xclip",
    "xdg-open",
    "xsel",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Not for the iPad.
    Real,
    /// `print` is what the program says when it was done.
    Send {
        requests: Vec<Request>,
        print: String,
    },
    /// What is asked for comes on standard input.
    Read(Input),
    /// The same from a file.
    File(PathBuf, Input),
    Paste {
        primary: bool,
        /// Ends with a line end, whatever was copied.
        ends_line: bool,
    },
    /// The answer is known here.
    Print(String),
}

impl Plan {
    pub fn send(requests: Vec<Request>) -> Self {
        Self::Send {
            requests,
            print: String::new(),
        }
    }
}

/// What standard input is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Text to copy, without its last line end if `trim`.
    Copy {
        trim: bool,
        primary: bool,
    },
    Picture {
        mime: String,
    },
    /// For `osascript`, with its arguments.
    Script(Vec<String>),
    /// The body of a notification.
    Message {
        title: String,
        tag: String,
    },
}

/// `has_input` tells that standard input is not a terminal.
pub fn plan(name: &str, arguments: &[OsString], has_input: bool) -> Result<Plan> {
    let mut words = Vec::new();
    for argument in arguments {
        // No name that is not UTF-8 can be told to the iPad.
        let Some(word) = argument.to_str() else {
            return Ok(Plan::Real);
        };
        words.push(word);
    }
    match name {
        "open" => open(&words),
        "xdg-open" => match words.as_slice() {
            [target] if !target.starts_with('-') => {
                Ok(Plan::send(vec![open_one(target, false, 2)?]))
            }
            _ => Ok(Plan::Real),
        },
        "pbcopy" => Ok(clipboard::pbcopy(&words)),
        "pbpaste" => Ok(clipboard::pbpaste(&words)),
        "wl-copy" => Ok(clipboard::wl_copy(&words)),
        "wl-paste" => Ok(clipboard::wl_paste(&words)),
        "xclip" => Ok(clipboard::xclip(&words)),
        "xsel" => Ok(clipboard::xsel(&words, has_input)),
        "notify-send" => Ok(notify_send(&words)),
        "terminal-notifier" => Ok(terminal_notifier(&words, has_input)),
        "osascript" => Ok(script(&words)),
        "afplay" | "aplay" | "paplay" => Ok(play(name, &words)),
        _ => Ok(Plan::Real),
    }
}

/// `open` of macOS. An app that is asked for by name has a target for the
/// iPad or none at all: then it is the host's.
fn open(words: &[&str]) -> Result<Plan> {
    let mut targets = Vec::new();
    let (mut reveal, mut app) = (false, false);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "--args" => break,
            "--" => targets.extend(words.by_ref().copied()),
            "-a" | "-b" => {
                app = true;
                words.next();
            }
            "-u" | "--url" => targets.extend(words.next().copied()),
            "-h" | "-s" | "-i" | "-o" | "--stdin" | "--stdout" | "--stderr" | "--env"
            | "--arch" => {
                words.next();
            }
            "--reveal" => reveal = true,
            "--background" | "--fresh" | "--hide" | "--new" | "--wait-apps" => {}
            long if long.starts_with("--") => return Ok(Plan::Real),
            // Letters may stand together; `a`, `b` and `u` take the next word.
            letters if letters.starts_with('-') => {
                for letter in letters.chars().skip(1) {
                    match letter {
                        'R' => reveal = true,
                        'a' | 'b' => {
                            app = true;
                            words.next();
                        }
                        'u' => targets.extend(words.next().copied()),
                        'W' | 'n' | 'g' | 'j' | 'F' | 'e' | 't' => {}
                        _ => return Ok(Plan::Real),
                    }
                }
            }
            target => targets.push(target),
        }
    }
    // `open -Ra App` asks whether the host has the app.
    if targets.is_empty() || (reveal && app) {
        return Ok(Plan::Real);
    }
    let requests = targets
        .into_iter()
        .map(|target| open_one(target, reveal, 1));
    Ok(Plan::send(requests.collect::<Result<_>>()?))
}

/// A URL as it is, a file by its absolute path.
fn open_one(target: &str, reveal: bool, exit_code: u8) -> Result<Request> {
    let request = |target: String| Request::Open { target, reveal };
    let file = target
        .strip_prefix("file://localhost/")
        .or_else(|| target.strip_prefix("file:///"));
    let path = match file {
        Some(path) => PathBuf::from("/").join(percent_decoded(path)),
        None if is_url(target) && !Path::new(target).exists() => {
            return Ok(request(target.to_owned()));
        }
        None => std::path::absolute(target)?,
    };
    if !path.exists() {
        return Err(Error::NoFile { path, exit_code });
    }
    Ok(request(path.to_string_lossy().into_owned()))
}

fn is_url(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| {
        let mut letters = scheme.chars();
        letters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && letters.all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter))
    })
}

/// `%20` as a space. What is no such pair stays.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let pair = text.get(at + 1..at + 3).filter(|_| *byte == b'%');
        match pair.and_then(|pair| u8::from_str_radix(pair, 16).ok()) {
            Some(value) => {
                decoded.push(value);
                at += 3;
            }
            None => {
                decoded.push(*byte);
                at += 1;
            }
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| text.to_owned())
}

fn notify_send(words: &[&str]) -> Plan {
    const WITH_VALUE: [&str; 9] = [
        "--action",
        "--app-name",
        "--category",
        "--expire-time",
        "--hint",
        "--icon",
        "--replace-id",
        "--urgency",
        "--app-icon",
    ];
    let mut texts: Vec<&str> = Vec::new();
    let mut tag = String::new();
    let mut prints_id = false;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "--" => texts.extend(words.by_ref()),
            "-r" | "--replace-id" => tag = words.next().unwrap_or(&"").to_string(),
            "-A" | "-a" | "-c" | "-t" | "-h" | "-i" | "-u" => {
                words.next();
            }
            "-p" | "--print-id" => prints_id = true,
            "-e" | "--transient" | "-w" | "--wait" => {}
            "--help" | "-?" | "-v" | "--version" => return Plan::Real,
            long if long.starts_with("--") => match long.split_once('=') {
                Some(("--replace-id", value)) => value.clone_into(&mut tag),
                Some(_) => {}
                None if WITH_VALUE.contains(&long) => {
                    words.next();
                }
                None => {}
            },
            // The value may follow the letter at once: `-ucritical`.
            letter if letter.starts_with('-') && letter.len() > 1 => {}
            text => texts.push(text),
        }
    }
    let [title, body @ ..] = texts.as_slice() else {
        return Plan::Real;
    };
    if prints_id && tag.is_empty() {
        // For a later one that replaces it.
        tag = std::process::id().to_string();
    }
    let print = if prints_id {
        format!("{tag}\n")
    } else {
        String::new()
    };
    let requests = vec![Request::Notify {
        title: (*title).to_owned(),
        body: body.join(" "),
        tag,
    }];
    Plan::Send { requests, print }
}

fn terminal_notifier(words: &[&str], has_input: bool) -> Plan {
    let (mut title, mut subtitle, mut body, mut tag) = ("Terminal", "", None, "");
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let value = match *word {
            "-ignoreDnD" => continue,
            "-help" | "-version" | "-list" => return Plan::Real,
            _ => words.next().copied().unwrap_or_default(),
        };
        match *word {
            "-title" => title = value,
            "-subtitle" => subtitle = value,
            "-message" => body = Some(value),
            "-group" => tag = value,
            "-remove" if value == "ALL" => return Plan::Real,
            "-remove" => {
                let tag = value.to_owned();
                return Plan::send(vec![Request::NotifyEnd { tag }]);
            }
            _ => {}
        }
    }
    let (title, tag) = (title.to_owned(), tag.to_owned());
    match body {
        Some(body) => {
            let lines = [subtitle, body].into_iter().filter(|line| !line.is_empty());
            let body = lines.collect::<Vec<_>>().join("\n");
            Plan::send(vec![Request::Notify { title, body, tag }])
        }
        None if has_input => Plan::Read(Input::Message { title, tag }),
        None => Plan::Real,
    }
}

/// `osascript` with its script on the command line, in a file or on standard
/// input.
fn script(words: &[&str]) -> Plan {
    let mut lines: Vec<&str> = Vec::new();
    let mut words = words.iter().copied().peekable();
    while let Some(option) = words.next_if(|word| word.starts_with('-') && word.len() > 1) {
        match option {
            "--" => break,
            "-e" => lines.extend(words.next()),
            "-l" if words.next().is_some_and(|name| name == "AppleScript") => {}
            // JavaScript, or something to find out.
            _ => return Plan::Real,
        }
    }
    let file = if lines.is_empty() { words.next() } else { None };
    let arguments: Vec<String> = words.map(str::to_owned).collect();
    match file {
        _ if !lines.is_empty() => {
            osascript::requests(&lines.join("\n"), &arguments).map_or(Plan::Real, Plan::send)
        }
        Some(file) if file != "-" => Plan::File(file.into(), Input::Script(arguments)),
        _ => Plan::Read(Input::Script(arguments)),
    }
}

/// Herdr's own sounds by name, others by path.
fn play(player: &str, words: &[&str]) -> Plan {
    let mut file = None;
    let mut most = f32::INFINITY;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let takes_value = match player {
            "afplay" => ["-v", "-t", "-r", "-q", "--volume", "--time", "--rate"].contains(word),
            "aplay" => ["-D", "-t", "-c", "-f", "-r", "-d", "-s", "-F", "-B"].contains(word),
            _ => ["-d", "-s", "-n"].contains(word),
        };
        if takes_value {
            let value = words.next().copied().unwrap_or_default();
            let is_time = matches!(
                (player, *word),
                ("afplay", "-t" | "--time") | ("aplay", "-d")
            );
            if is_time && let Ok(seconds) = value.parse() {
                most = seconds;
            }
        } else if !word.starts_with('-') {
            file = Some(*word);
        }
    }
    let path = file.and_then(|file| std::path::absolute(file).ok());
    let Some(path) = path.filter(|path| path.is_file()) else {
        return Plan::Real;
    };
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let own = stem.strip_prefix("herdr-app-");
    let own = own.and_then(|rest| rest.split_once('-'));
    let name = match own {
        Some((_, name @ ("done" | "blocked"))) => name.to_owned(),
        _ => path.to_string_lossy().into_owned(),
    };
    let seconds = sound::seconds(&path).min(most).max(0.0);
    Plan::send(vec![Request::Sound { name, seconds }])
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
