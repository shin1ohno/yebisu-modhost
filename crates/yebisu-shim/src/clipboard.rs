//! The programs that copy and paste. The iPad has one clipboard; X11's primary
//! selection stays on the host, and there is no secondary one.

use std::path::PathBuf;

use crate::{
    ask::Request,
    programs::{Input, Plan},
};

/// What a clipboard program says when asked for the kinds of content.
const TYPES: &str = "text/plain;charset=utf-8\ntext/plain\nUTF8_STRING\nSTRING\nTEXT\n";

/// The kind of content that is copied, from what the option says.
enum Kind {
    Text,
    Picture(String),
    Other,
}

fn kind(option: Option<&str>) -> Kind {
    let kind = option.unwrap_or_default().to_ascii_lowercase();
    if kind.starts_with("text") || ["string", "utf8_string"].contains(&kind.as_str()) {
        Kind::Text
    } else if kind.starts_with("image/") {
        Kind::Picture(kind)
    } else {
        Kind::Other
    }
}

fn given(text: &str, primary: bool) -> Plan {
    let text = text.to_owned();
    Plan::send(vec![Request::Copy { text, primary }])
}

fn paste(primary: bool, ends_line: bool) -> Plan {
    Plan::Paste { primary, ends_line }
}

pub fn pbcopy(words: &[&str]) -> Plan {
    if is_general(words) {
        Plan::Read(Input::Copy {
            trim: false,
            primary: false,
        })
    } else {
        Plan::Real
    }
}

pub fn pbpaste(words: &[&str]) -> Plan {
    let words = match words {
        ["-Prefer", _, rest @ ..] => rest,
        words => words,
    };
    if is_general(words) {
        paste(false, false)
    } else {
        Plan::Real
    }
}

/// macOS has more pasteboards, which only programs of the host see.
fn is_general(words: &[&str]) -> bool {
    matches!(words, [] | ["-pboard", "general"])
}

pub fn wl_copy(words: &[&str]) -> Plan {
    let mut text: Vec<&str> = Vec::new();
    let (mut trim, mut primary, mut picture) = (false, false, None);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "--" => text.extend(words.by_ref()),
            "-n" | "--trim-newline" => trim = true,
            "-p" | "--primary" => primary = true,
            "-o" | "--paste-once" | "-f" | "--foreground" => {}
            "-c" | "--clear" => return given("", primary),
            "-s" | "--seat" => {
                words.next();
            }
            other => {
                let option = match other {
                    "-t" | "--type" => words.next().copied(),
                    other => other.strip_prefix("--type="),
                };
                match kind(option) {
                    _ if option.is_none() && !other.starts_with('-') => text.push(other),
                    Kind::Text => picture = None,
                    Kind::Picture(mime) => picture = Some(mime),
                    Kind::Other => return Plan::Real,
                }
            }
        }
    }
    match picture {
        // No picture is typed on a command line.
        Some(mime) if text.is_empty() && !primary => Plan::Read(Input::Picture { mime }),
        Some(_) => Plan::Real,
        None if text.is_empty() => Plan::Read(Input::Copy { trim, primary }),
        None => given(&text.join(" "), primary),
    }
}

pub fn wl_paste(words: &[&str]) -> Plan {
    let (mut ends_line, mut primary) = (true, false);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match *word {
            "-n" | "--no-newline" => ends_line = false,
            "-l" | "--list-types" => return Plan::Print(TYPES.to_owned()),
            "-p" | "--primary" => primary = true,
            "-s" | "--seat" => {
                words.next();
            }
            other => {
                let option = match other {
                    "-t" | "--type" => words.next().copied(),
                    other => other.strip_prefix("--type="),
                };
                let Kind::Text = kind(option) else {
                    return Plan::Real;
                };
            }
        }
    }
    paste(primary, ends_line)
}

/// Options may be shortened as long as they are clear: `-sel c`.
pub fn xclip(words: &[&str]) -> Plan {
    let (mut out, mut trim, mut primary) = (false, false, true);
    let (mut picture, mut lists, mut file) = (None, false, None);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let short = |option: &str| word.len() > 1 && option.starts_with(word);
        match *word {
            "-i" | "-in" => {}
            "-o" | "-out" => out = true,
            word if short("-rmlastnl") || word == "-r" => trim = true,
            _ if short("-selection") => match words.next().and_then(|name| name.chars().next()) {
                Some('c') => primary = false,
                Some('p') => primary = true,
                _ => return Plan::Real,
            },
            _ if short("-display") || short("-loops") => {
                words.next();
            }
            _ if short("-target") => match words.next().copied() {
                Some("TARGETS") => lists = true,
                option => match kind(option) {
                    Kind::Text => picture = None,
                    Kind::Picture(mime) => picture = Some(mime),
                    Kind::Other => return Plan::Real,
                },
            },
            _ if short("-silent") || short("-quiet") || short("-verbose") || short("-noutf8") => {}
            name if !name.starts_with('-') && file.is_none() => file = Some(PathBuf::from(name)),
            // Help, several files, and what else there is.
            _ => return Plan::Real,
        }
    }
    if out {
        return match picture {
            _ if lists => Plan::Print(TYPES.to_owned()),
            None => paste(primary, false),
            Some(_) => Plan::Real,
        };
    }
    let input = match picture {
        _ if lists => return Plan::Real,
        Some(_) if primary => return Plan::Real,
        Some(mime) => Input::Picture { mime },
        None => Input::Copy { trim, primary },
    };
    match file {
        Some(file) => Plan::File(file, input),
        None => Plan::Read(input),
    }
}

/// `has_input` tells that standard input is not a terminal.
pub fn xsel(words: &[&str], has_input: bool) -> Plan {
    let (mut mode, mut primary, mut trim) = (None, true, false);
    for word in words {
        let letters = match *word {
            "--input" => "i",
            "--output" => "o",
            "--clear" => "c",
            "--delete" => "d",
            "--clipboard" => "b",
            "--primary" => "p",
            "--nodetach" => "n",
            "--trim" => "t",
            word if word.starts_with('-') && !word.starts_with("--") => &word[1..],
            _ => return Plan::Real,
        };
        for letter in letters.chars() {
            match letter {
                'i' | 'o' | 'c' => mode = Some(letter),
                'd' => mode = Some('c'),
                'b' => primary = false,
                'p' => primary = true,
                't' if *word == "--trim" => trim = true,
                'n' => {}
                _ => return Plan::Real,
            }
        }
    }
    match mode {
        Some('c') => given("", primary),
        Some('i') => Plan::Read(Input::Copy { trim, primary }),
        None if has_input => Plan::Read(Input::Copy { trim, primary }),
        _ => paste(primary, false),
    }
}
