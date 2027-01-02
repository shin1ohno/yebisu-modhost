//! The two things mods use `osascript` for that an iPad can do: `display
//! notification` and `set the clipboard`. A script made of these, with what
//! usually stands around them, is understood as a whole or not at all: then it
//! is the host's.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use crate::ask::Request;

/// Texts of a notification are short, files a script reads need not be.
const MAX_TEXT_FILE: u64 = 900 << 10;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String),
    /// Names and keywords, which do not care about case.
    Word(String),
    Number(String),
    /// The inside of `«class PNGf»`.
    Class(String),
    Mark(char),
    LineEnd,
}

#[derive(Clone, Debug)]
enum Value {
    Text(String),
    /// What came after the script on the command line.
    Arguments,
    File(PathBuf),
    /// The contents of a file.
    Contents(PathBuf),
    Picture(PathBuf, &'static str),
}

/// What a script asks for, in order; `None` when it asks for anything else.
pub fn requests(script: &str, arguments: &[String]) -> Option<Vec<Request>> {
    let mut run = Run {
        tokens: tokens(script)?,
        at: 0,
        arguments,
        names: HashMap::from([("argv".to_owned(), Value::Arguments)]),
        requests: Vec::new(),
    };
    while run.at < run.tokens.len() {
        run.statement()?;
        run.line_end()?;
    }
    (!run.requests.is_empty()).then_some(run.requests)
}

fn tokens(script: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut rest = script;
    while let Some(first) = rest.chars().next() {
        let after = rest.get(first.len_utf8()..)?;
        rest = match first {
            '\n' | '\r' => {
                tokens.push(Token::LineEnd);
                after
            }
            // The line goes on in the next one.
            '¬' => after.trim_start(),
            '"' => {
                let (text, after) = quoted(after)?;
                tokens.push(Token::Text(text));
                after
            }
            '«' => {
                let (class, after) = after.split_once('»')?;
                let class = class.trim().trim_start_matches("class").trim();
                tokens.push(Token::Class(class.to_owned()));
                after
            }
            '#' => to_line_end(after),
            '-' if after.starts_with('-') => to_line_end(after),
            '(' if after.starts_with('*') => after.split_once("*)")?.1,
            '&' | '(' | ')' | '{' | '}' | ',' => {
                tokens.push(Token::Mark(first));
                after
            }
            _ if first.is_whitespace() => after,
            _ if first.is_alphabetic() || first == '_' => {
                let (word, after) = split_while(rest, |c| c.is_alphanumeric() || c == '_');
                tokens.push(Token::Word(word.to_lowercase()));
                after
            }
            _ if first.is_ascii_digit() => {
                let (number, after) = split_while(rest, |c| c.is_ascii_digit() || c == '.');
                tokens.push(Token::Number(number.to_owned()));
                after
            }
            _ => return None,
        };
    }
    Some(tokens)
}

fn to_line_end(text: &str) -> &str {
    text.find(['\n', '\r']).map_or("", |end| &text[end..])
}

fn split_while(text: &str, belongs: impl Fn(char) -> bool) -> (&str, &str) {
    let end = text.find(|c| !belongs(c)).unwrap_or(text.len());
    text.split_at(end)
}

/// The text up to its closing quote, and what follows.
fn quoted(rest: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut letters = rest.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some((text, rest.get(at + 1..)?)),
            '\\' => text.push(match letters.next()?.1 {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            }),
            other => text.push(other),
        }
    }
    None
}

struct Run<'a> {
    tokens: Vec<Token>,
    at: usize,
    arguments: &'a [String],
    names: HashMap<String, Value>,
    requests: Vec<Request>,
}

impl Run<'_> {
    /// Takes these words if they come next.
    fn words(&mut self, wanted: &str) -> bool {
        let next = self.tokens.get(self.at..).unwrap_or_default();
        let count = wanted.split(' ').count();
        let same = next.len() >= count
            && next
                .iter()
                .zip(wanted.split(' '))
                .all(|(token, wanted)| matches!(token, Token::Word(word) if word == wanted));
        self.at += if same { count } else { 0 };
        same
    }

    fn mark(&mut self, wanted: char) -> bool {
        let same = self.tokens.get(self.at) == Some(&Token::Mark(wanted));
        self.at += usize::from(same);
        same
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned()?;
        self.at += 1;
        Some(token)
    }

    fn name(&mut self) -> Option<String> {
        match self.next()? {
            Token::Word(name) => Some(name),
            _ => None,
        }
    }

    fn is_at_line_end(&self) -> bool {
        matches!(self.tokens.get(self.at), None | Some(Token::LineEnd))
    }

    /// `None` when the line has more than was understood.
    fn line_end(&mut self) -> Option<()> {
        let ends = self.is_at_line_end();
        self.at += 1;
        ends.then_some(())
    }

    fn skip_line(&mut self) {
        while !self.is_at_line_end() {
            self.at += 1;
        }
    }

    fn statement(&mut self) -> Option<()> {
        if self.is_at_line_end() || self.words("try") {
            return Some(());
        }
        if self.words("end") {
            self.skip_line();
            return Some(());
        }
        if self.words("on error") {
            // Nothing here fails, so this part never runs.
            while !self.words("end try") {
                self.skip_line();
                self.line_end()?;
                if self.at >= self.tokens.len() {
                    return None;
                }
            }
            return Some(());
        }
        if self.words("on run") {
            return self.parameters();
        }
        if self.words("tell application") || self.words("tell app") {
            let Token::Text(_) = self.next()? else {
                return None;
            };
            return if self.words("to") {
                self.statement()
            } else {
                Some(())
            };
        }
        if self.words("delay") {
            return self.value().map(drop);
        }
        if self.words("return") {
            // The rest of the script does not run.
            self.at = self.tokens.len();
            return Some(());
        }
        if self.words("display notification") {
            return self.notification();
        }
        if self.words("set the clipboard to") || self.words("set clipboard to") {
            let value = self.value()?;
            self.requests.push(self.copy(value)?);
            return Some(());
        }
        if self.words("set") {
            let name = self.name()?;
            if !self.words("to") {
                return None;
            }
            let value = self.value()?;
            self.names.insert(name, value);
            return Some(());
        }
        None
    }

    /// `on run`, `on run argv` or `on run {title, body}`.
    fn parameters(&mut self) -> Option<()> {
        if self.is_at_line_end() {
            return Some(());
        }
        if !self.mark('{') {
            let name = self.name()?;
            self.names.insert(name, Value::Arguments);
            return Some(());
        }
        let mut arguments = self.arguments.iter();
        while !self.mark('}') {
            let name = self.name()?;
            let value = Value::Text(arguments.next()?.clone());
            self.names.insert(name, value);
            self.mark(',');
        }
        Some(())
    }

    fn notification(&mut self) -> Option<()> {
        let (mut title, mut subtitle, mut body) = (String::new(), String::new(), String::new());
        let starts = |run: &mut Self| {
            [("with title", 0), ("subtitle", 1), ("sound name", 2)]
                .into_iter()
                .find(|(words, _)| run.words(words))
                .map(|(_, part)| part)
        };
        let mut part = starts(self);
        if part.is_none() && !self.is_at_line_end() {
            body = self.text()?;
            part = starts(self);
        }
        while let Some(which) = part {
            let text = self.text()?;
            match which {
                0 => title = text,
                1 => subtitle = text,
                // The iPad has its own sound for notifications.
                _ => {}
            }
            part = starts(self);
        }
        let lines = [subtitle, body].into_iter().filter(|line| !line.is_empty());
        self.requests.push(Request::Notify {
            title: if title.is_empty() {
                "Script Editor".to_owned()
            } else {
                title
            },
            body: lines.collect::<Vec<_>>().join("\n"),
            tag: String::new(),
        });
        Some(())
    }

    fn copy(&self, value: Value) -> Option<Request> {
        let file = |path: PathBuf, mime: &str| {
            let path = std::path::absolute(path)
                .ok()
                .filter(|path| path.is_file())?;
            Some(Request::CopyFile {
                path: path.to_str()?.to_owned(),
                mime: mime.to_owned(),
            })
        };
        match value {
            Value::Picture(path, mime) => file(path, mime),
            Value::File(path) => {
                let mime = picture_type(&path).unwrap_or("application/octet-stream");
                file(path, mime)
            }
            value => Some(Request::Copy {
                text: self.as_text(value)?,
                primary: false,
            }),
        }
    }

    fn as_text(&self, value: Value) -> Option<String> {
        match value {
            Value::Text(text) => Some(text),
            Value::Contents(path) => {
                let small = std::fs::metadata(&path)
                    .is_ok_and(|about| about.is_file() && about.len() <= MAX_TEXT_FILE);
                small.then(|| std::fs::read_to_string(path).ok()).flatten()
            }
            Value::Arguments | Value::File(_) | Value::Picture(..) => None,
        }
    }

    fn text(&mut self) -> Option<String> {
        let value = self.value()?;
        self.as_text(value)
    }

    /// Terms joined by `&`, then `as text` or `as «class PNGf»`.
    fn value(&mut self) -> Option<Value> {
        let mut value = self.term()?;
        while self.mark('&') {
            let next = self.term()?;
            value = Value::Text(self.as_text(value)? + &self.as_text(next)?);
        }
        while self.words("as") {
            let kind = match self.next()? {
                Token::Class(kind) => kind,
                Token::Word(first) => {
                    let two = ["picture", "text"].iter().find(|second| self.words(second));
                    two.map_or(first.clone(), |second| format!("{first} {second}"))
                }
                _ => return None,
            };
            value = match (value, kind.as_str()) {
                (Value::Contents(path), "PNGf" | "png picture") => {
                    Value::Picture(path, "image/png")
                }
                (Value::Contents(path), "JPEG" | "jpeg picture") => {
                    Value::Picture(path, "image/jpeg")
                }
                (Value::Contents(path), "GIFf" | "gif picture") => {
                    Value::Picture(path, "image/gif")
                }
                (Value::Contents(path), "TIFF" | "tiff picture") => {
                    Value::Picture(path, "image/tiff")
                }
                (value, "text" | "string" | "unicode text" | "utf8") => {
                    Value::Text(self.as_text(value)?)
                }
                _ => return None,
            };
        }
        Some(value)
    }

    fn term(&mut self) -> Option<Value> {
        if self.mark('(') {
            let value = self.value()?;
            return self.mark(')').then_some(value);
        }
        if self.words("posix file") {
            return Some(Value::File(self.term_text()?.into()));
        }
        if self.words("read") {
            return match self.term()? {
                Value::File(path) => Some(Value::Contents(path)),
                _ => None,
            };
        }
        let first = self.words("first item of") || self.words("first item in");
        if first || self.words("item") {
            let number = if first {
                1
            } else {
                let number = self.term_text()?.parse::<usize>().ok()?;
                (self.words("of") || self.words("in")).then_some(number)?
            };
            let Value::Arguments = self.term()? else {
                return None;
            };
            let argument = self.arguments.get(number.checked_sub(1)?)?;
            return Some(Value::Text(argument.clone()));
        }
        let text = match self.next()? {
            Token::Text(text) | Token::Number(text) => text,
            Token::Word(name) => match name.as_str() {
                "return" => "\r".to_owned(),
                "linefeed" => "\n".to_owned(),
                "tab" => "\t".to_owned(),
                "space" => " ".to_owned(),
                "quote" => "\"".to_owned(),
                name => return self.names.get(name).cloned(),
            },
            _ => return None,
        };
        Some(Value::Text(text))
    }

    fn term_text(&mut self) -> Option<String> {
        let value = self.term()?;
        self.as_text(value)
    }
}

/// By the name, as the Finder would copy it.
fn picture_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "tif" | "tiff" => Some("image/tiff"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

#[cfg(test)]
#[path = "osascript_tests.rs"]
mod tests;
