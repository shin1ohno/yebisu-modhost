//! Herdr's folder for the iPad's window, and texts that name the usual one. The iPad has a
//! folder of its own on every host, and most code finds Herdr's by asking for it. What has
//! the usual path written down would read and write the desktop app's, so that path leads
//! here in what an entry brings.
//!
//! The rule is one: where a text goes into the folder `herdr-app` of the folder for
//! settings, however it is put together, `yebisu/` stands in front of that name. Two things
//! stay. What is said about another computer is meant as it stands, because there is no
//! iPad's folder there. And in a list of places of a home folder, as a tool has them that
//! looks for a file or guards what may not be read, both places stand afterwards.

use std::{fs, ops::Range, path::Path};

use serde_json::Value;

use crate::place::text::{patterns, tail};

/// Herdr's folder in a home folder, as everybody knows it.
pub const USUAL: &str = ".config/herdr-app";
/// The one for the iPad. Some code tells a core by the last name of its folder, so that is
/// the usual one.
pub const IPADS: &str = ".config/yebisu/herdr-app";

const NAME: &str = "herdr-app";
/// What stands in front of that.
const ABOVE: &str = "yebisu";
/// More than a text that somebody wrote has.
const MOST_BYTES: u64 = 16 << 20;
/// Characters of one line that are looked at, to each side.
const NEAR: usize = 200;

patterns! {
    /// `~/.config/`, `${XDG_CONFIG_HOME:-$HOME/.config}/`, `$CONFIG/`
    IN_A_PATH = r#"(?:^|[^\w)\]])\.config["'`)}\]]*/$|\$\{?(?:process\.env\.)?(?i:\w*(?:config|cfg|xdg)\w*)["'}]*/$"#;
    /// `\/\.config\/`, `[\\/]\.config[\\/]`: code finds the home folder by taking off the rest.
    IN_A_PATTERN = r"\\\.config(\\/|\[[\\/]+\][+*?]?)$";
    /// `".config", "`, `".config" / "`, `xdg() + "/`, `config.join("`
    JOINED = r#"(?:(?:^|[^\w)\]])\.config|(?:^|[^\w.]|\benv\.)(?i:\w*(?:config|cfg|xdg)\w*)(?:\(\))?)["'`)}\]]*\s*(?:[,+/]|\.(?:join|Join|appending\w*)\()[\s(]*[bfr]?["'`]/?$"#;
    /// Another name begins there, or a pattern for several.
    GOES_ON = r"^(?:[A-Za-z0-9_*$\[{-]|\.[A-Za-z0-9_])";
    IS_A_KEY = r#"^["'`]\s*:"#;
    ELSEWHERE = r#"--on[ =]|["']--on["']\s*,|[{,]\s*on\s*:|\bssh\s+["'$\w-]|["']ssh["']|\bscp\s|\bREMOTE|\bremote_|\bremote[A-Z]|\bmachine\s*[?)\]]|[(\[.{]\s*machine\b|/mnt/\w"#;
    /// The beginning of a place in a home folder.
    PLACE = r#"^(~/|\$HOME/|/|)\.\w"#;
    DOCUMENT = r"(?i)^(?:readme|recipe|changelog|changes|history|licen[cs]es?|notices?|copying|authors|contributing|security|third[-_]party)(?:[-_. ][^/]*)?$";
    WORDS = r"(?i)^[^.]*$|\.(?:md|markdown|txt|rst|adoc|html?)$";
    PART = r#"[\w$]$"#;

    /// Herdr's program as a word of a shell.
    SHELL_BEFORE = r#"(?:^|[\s(`"'|&;={!])$"#;
    SHELL_AFTER = r"^ (?:do|status|ls|commands|check|shot|docs)\b";
    LOOKED_FOR = r"\b(?:command -v|which|type|hash)\s+$";
    OF_THE_PERSON = r"(?:~|\$HOME|\$\{HOME\})/\.local/bin/$";
    /// As the first one of a list, and as what is given to a call.
    LIST_BEFORE = r#"\[\s*["']$"#;
    LIST_AFTER = r#"^["']\s*,\s*["'](?:do|status|ls|commands|check|shot|docs)\b"#;
    CALL_BEFORE = r#"(?i)(?:exec|spawn|run|popen|call|output|which)\w*\(\s*["'`]$"#;
    CALL_AFTER = r#"^["'`]\s*[,)]"#;
}

/// A piece of a text that gets another one in its place.
type Change = (Range<usize>, String);

/// The text with every path to Herdr's usual folder leading to the iPad's. Nothing if it
/// has none.
pub fn led(text: &str) -> Option<String> {
    let mut changes: Vec<Change> = Vec::new();
    for (at, _) in text.match_indices(NAME) {
        if changes.last().is_some_and(|(place, _)| at < place.end) {
            continue;
        }
        let Some(slash) = slash_before(text, at) else {
            continue;
        };
        if let Some(place) = in_a_list(text, at) {
            let old = &text[place.clone()];
            let at = at - place.start;
            let new = format!("{}{ABOVE}{slash}{}, {old}", &old[..at], &old[at..]);
            changes.push((place, new));
        } else if !ELSEWHERE.is_in(line_at(text, at)) {
            changes.push((at..at, format!("{ABOVE}{slash}")));
        }
    }
    written(text, &changes)
}

fn written(text: &str, changes: &[Change]) -> Option<String> {
    let mut out = String::with_capacity(text.len() + changes.len() * ABOVE.len());
    let mut done = 0;
    for (place, new) in changes {
        out += &text[done..place.start];
        out += new;
        done = place.end;
    }
    out += &text[done..];
    (!changes.is_empty()).then_some(out)
}

/// What parts the name at this place from the folder above it, if the two are Herdr's
/// folder in the one for settings.
fn slash_before(text: &str, at: usize) -> Option<String> {
    let (before, after) = (tail(&text[..at], NEAR), &text[at + NAME.len()..]);
    let after = head(after, 8);
    if let Some(slash) = IN_A_PATTERN.groups(before) {
        return Some(slash.text(1).to_owned());
    }
    let is_it = !GOES_ON.is_in(after)
        && (IN_A_PATH.is_in(before) || JOINED.is_in(before) && !IS_A_KEY.is_in(after));
    is_it.then(|| "/".to_owned())
}

fn head(text: &str, count: usize) -> &str {
    let end = text.char_indices().nth(count);
    end.map_or(text, |(end, _)| &text[..end])
}

/// What stands near a place on the same line.
fn line_at(text: &str, at: usize) -> &str {
    let before = tail(&text[..at], NEAR);
    let before = before.rsplit('\n').next().unwrap_or_default();
    let after = head(&text[at..], NEAR);
    let after = after.split('\n').next().unwrap_or_default();
    &text[at - before.len()..at + after.len()]
}

/// The whole string in quotes around this place, if it is a place in a home folder and
/// stands beside another one in a list. The parts of a path that is put together are none.
fn in_a_list(text: &str, at: usize) -> Option<Range<usize>> {
    let before = tail(&text[..at], NEAR);
    let quotes = ['"', '\'', '`'];
    let (open, quote) = before
        .char_indices()
        .rev()
        .find(|(_, c)| quotes.contains(c))?;
    let open = at - before.len() + open;
    let close = at + head(&text[at..], NEAR).find([quote, '\n'])?;
    let inner = &text[open + 1..close];
    let begins = PLACE.groups(inner)?.text(1).to_owned();
    if !text[close..].starts_with(quote) || !inner[begins.len()..].starts_with(USUAL) {
        return None;
    }
    let is_alike = |other: &str| {
        let groups = PLACE.groups(other);
        groups.is_some_and(|groups| groups.text(1) == begins)
    };
    let next = text[close + 1..].trim_start().strip_prefix(',');
    let next = next.and_then(|next| next.trim_start().strip_prefix(quote));
    let last = text[..open].trim_end().strip_suffix(',');
    let last = last.and_then(|last| last.trim_end().strip_suffix(quote));
    let last = last.and_then(|last| tail(last, NEAR).rsplit(quote).next());
    let has_others = next.is_some_and(is_alike) || last.is_some_and(is_alike);
    (has_others && !is_in_a_call(&text[..open])).then_some(open..close + 1)
}

/// Whether the last bracket that is open belongs to a call, as in `join("a", "b"`.
fn is_in_a_call(before: &str) -> bool {
    let before = tail(before, 4 * NEAR);
    let mut depth = 0;
    for (at, c) in before.char_indices().rev() {
        match c {
            ')' | ']' | '}' => depth += 1,
            '(' | '[' | '{' if depth > 0 => depth -= 1,
            '(' => return PART.is_in(&before[..at]),
            '[' | '{' => return false,
            _ => {}
        }
    }
    false
}

/// The text with `program` in the place of Herdr's own where it is started, be it in a
/// shell, by a script or by who reads that. Nothing if it starts none.
pub fn called(text: &str, program: &str) -> Option<String> {
    let mut changes: Vec<Change> = Vec::new();
    for (at, _) in text.match_indices(NAME) {
        let (before, after) = (
            tail(&text[..at], NEAR),
            head(&text[at + NAME.len()..], NEAR),
        );
        let end = at + NAME.len();
        if let Some(path) = OF_THE_PERSON.groups(before) {
            if !GOES_ON.is_in(after) {
                changes.push((at - path.all().len()..end, program.to_owned()));
            }
            continue;
        }
        let in_shell = SHELL_BEFORE.is_in(before) && SHELL_AFTER.is_in(after)
            || LOOKED_FOR.is_in(before) && !GOES_ON.is_in(after);
        let in_code = LIST_BEFORE.is_in(before) && LIST_AFTER.is_in(after)
            || CALL_BEFORE.is_in(before) && CALL_AFTER.is_in(after);
        if in_shell || in_code {
            changes.push((at..end, program.to_owned()));
        }
    }
    written(text, &changes)
}

/// Whether a file is only there to be read by people. Other texts can be what a program
/// runs or what an agent goes by.
pub fn is_document(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut above = path.iter().rev().skip(1);
    WORDS.is_in(&name) && DOCUMENT.is_in(&name) || above.any(|part| part == "docs" || part == "doc")
}

/// The text of a file with `change` made to it. Nothing if it stays as it is, which is so
/// for a picture or a program too.
pub fn changed(path: &Path, change: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let about = fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > MOST_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if !bytes
        .windows(NAME.len())
        .any(|part| part == NAME.as_bytes())
    {
        return None;
    }
    change(std::str::from_utf8(&bytes).ok()?)
}

/// What [`led`] makes of an entry's file. `below` is its path in the folder of the entry.
pub fn led_file(path: &Path, below: &Path) -> Option<String> {
    (!is_document(below)).then(|| changed(path, &led))?
}

/// The same for every text in a value.
pub fn led_value(value: &Value) -> Value {
    match value {
        Value::String(text) => led(text).map_or_else(|| value.clone(), Value::String),
        Value::Array(all) => all.iter().map(led_value).collect(),
        Value::Object(all) => {
            let all = all.iter();
            all.map(|(key, value)| (key.clone(), led_value(value)))
                .collect()
        }
        other => other.clone(),
    }
}

#[cfg(test)]
#[path = "app_home_tests.rs"]
mod tests;
