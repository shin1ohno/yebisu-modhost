//! What each program's arguments ask for. Only what mods use is understood;
//! anything else is left to the real program.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::{Error, Result, ask::Request};

/// The names this program is installed under.
#[cfg_attr(not(test), allow(dead_code))]
pub const NAMES: [&str; 13] = [
    "afplay",
    "aplay",
    "notify-send",
    "open",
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

/// What a clipboard program says when asked for the kinds of content.
const TYPES: &str = "text/plain;charset=utf-8\ntext/plain\nUTF8_STRING\nSTRING\nTEXT\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Not for the iPad.
    Real,
    Send(Vec<Request>),
    Copy(Text),
    Paste(Output),
    /// The answer is known here.
    Print(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Given(String),
    /// From standard input, without a last line end if `trim`.
    Input {
        trim: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Nothing,
    Text,
    /// Ends with a line end.
    Line,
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
                Ok(Plan::Send(vec![open_one(target, false, 2)?]))
            }
            _ => Ok(Plan::Real),
        },
        "pbcopy" => Ok(Plan::Copy(Text::Input { trim: false })),
        "pbpaste" => Ok(Plan::Paste(Output::Text)),
        "wl-copy" => Ok(wl_copy(&words)),
        "wl-paste" => Ok(wl_paste(&words)),
        "xclip" => Ok(xclip(&words)),
        "xsel" => Ok(xsel(&words, has_input)),
        "notify-send" => Ok(notify_send(&words)),
        "terminal-notifier" => Ok(terminal_notifier(&words)),
        "afplay" | "aplay" | "paplay" => Ok(sound(&words)),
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
            // Letters may stand together; `a` and `b` take the next word.
            letters if letters.starts_with('-') => {
                for letter in letters.chars().skip(1) {
                    match letter {
                        'R' => reveal = true,
                        'a' | 'b' => {
                            app = true;
                            words.next();
                        }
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
    Ok(Plan::Send(requests.collect::<Result<_>>()?))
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

fn is_text(kind: &str) -> bool {
    let kind = kind.to_ascii_lowercase();
    kind.starts_with("text") || ["string", "utf8_string"].contains(&kind.as_str())
}

fn wl_copy(words: &[&str]) -> Plan {
    let mut text: Vec<&str> = Vec::new();
    let mut trim = false;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "--" => text.extend(words.by_ref()),
            "-n" | "--trim-newline" => trim = true,
            "-o" | "--paste-once" | "-f" | "--foreground" | "-p" | "--primary" => {}
            "-c" | "--clear" => return Plan::Copy(Text::Given(String::new())),
            "-t" | "--type" => {
                if !words.next().is_some_and(|kind| is_text(kind)) {
                    return Plan::Real;
                }
            }
            "-s" | "--seat" => {
                words.next();
            }
            other => match other.strip_prefix("--type=") {
                Some(kind) if is_text(kind) => {}
                _ if other.starts_with('-') && text.is_empty() => return Plan::Real,
                _ => text.push(other),
            },
        }
    }
    Plan::Copy(if text.is_empty() {
        Text::Input { trim }
    } else {
        Text::Given(text.join(" "))
    })
}

fn wl_paste(words: &[&str]) -> Plan {
    let mut output = Output::Line;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "-n" | "--no-newline" => output = Output::Text,
            "-l" | "--list-types" => return Plan::Print(TYPES.to_owned()),
            "-p" | "--primary" => {}
            "-t" | "--type" => {
                if !words.next().is_some_and(|kind| is_text(kind)) {
                    return Plan::Real;
                }
            }
            "-s" | "--seat" => {
                words.next();
            }
            other => match other.strip_prefix("--type=") {
                Some(kind) if is_text(kind) => {}
                _ => return Plan::Real,
            },
        }
    }
    Plan::Paste(output)
}

/// Options may be shortened as long as they are clear: `-sel c`.
fn xclip(words: &[&str]) -> Plan {
    let (mut out, mut trim) = (false, false);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let short = |option: &str| word.len() > 1 && option.starts_with(word);
        match *word {
            "-i" | "-in" => {}
            "-o" | "-out" => out = true,
            word if short("-rmlastnl") || word == "-r" => trim = true,
            _ if short("-selection") || short("-display") || short("-loops") => {
                words.next();
            }
            _ if short("-target") => match words.next() {
                Some(&"TARGETS") if out || words.clone().any(|word| word.starts_with("-o")) => {
                    return Plan::Print(TYPES.to_owned());
                }
                Some(kind) if is_text(kind) => {}
                _ => return Plan::Real,
            },
            _ if short("-silent") || short("-quiet") || short("-verbose") || short("-noutf8") => {}
            // Files to copy from, help, and what else there is.
            _ => return Plan::Real,
        }
    }
    if out {
        Plan::Paste(Output::Text)
    } else {
        Plan::Copy(Text::Input { trim })
    }
}

fn xsel(words: &[&str], has_input: bool) -> Plan {
    let mut mode = None;
    for word in words {
        let letters = match *word {
            "--input" => "i",
            "--output" => "o",
            "--clear" | "--delete" => "c",
            "--clipboard" | "--primary" | "--secondary" | "--nodetach" | "--trim" => "b",
            word if word.starts_with('-') && !word.starts_with("--") => &word[1..],
            _ => return Plan::Real,
        };
        for letter in letters.chars() {
            match letter {
                'i' | 'o' => mode = Some(letter),
                'c' | 'd' => return Plan::Copy(Text::Given(String::new())),
                'b' | 'p' | 's' | 'n' => {}
                _ => return Plan::Real,
            }
        }
    }
    match mode {
        Some('i') => Plan::Copy(Text::Input { trim: false }),
        None if has_input => Plan::Copy(Text::Input { trim: false }),
        _ => Plan::Paste(Output::Text),
    }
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
    let mut tag = "";
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "--" => texts.extend(words.by_ref()),
            "-r" | "--replace-id" => tag = words.next().unwrap_or(&""),
            "-A" | "-a" | "-c" | "-t" | "-h" | "-i" | "-u" => {
                words.next();
            }
            "-e" | "--transient" | "-w" | "--wait" | "-p" | "--print-id" => {}
            "--help" | "-?" | "-v" | "--version" => return Plan::Real,
            long if long.starts_with("--") => match long.split_once('=') {
                Some(("--replace-id", value)) => tag = value,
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
    Plan::Send(vec![Request::Notify {
        title: (*title).to_owned(),
        body: body.join(" "),
        tag: tag.to_owned(),
    }])
}

fn terminal_notifier(words: &[&str]) -> Plan {
    let (mut title, mut subtitle, mut body, mut tag) = ("Terminal", "", None, "");
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let value = match *word {
            "-ignoreDnD" => continue,
            "-help" | "-version" | "-list" | "-remove" => return Plan::Real,
            _ => words.next().copied().unwrap_or_default(),
        };
        match *word {
            "-title" => title = value,
            "-subtitle" => subtitle = value,
            "-message" => body = Some(value),
            "-group" => tag = value,
            _ => {}
        }
    }
    // Otherwise it reads the message from standard input.
    let Some(body) = body else {
        return Plan::Real;
    };
    let lines = [subtitle, body].into_iter().filter(|line| !line.is_empty());
    Plan::Send(vec![Request::Notify {
        title: title.to_owned(),
        body: lines.collect::<Vec<_>>().join("\n"),
        tag: tag.to_owned(),
    }])
}

/// Herdr's own sounds by name, others by path.
fn sound(words: &[&str]) -> Plan {
    let file = words.last().filter(|word| !word.starts_with('-'));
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
    Plan::Send(vec![Request::Sound { name }])
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
