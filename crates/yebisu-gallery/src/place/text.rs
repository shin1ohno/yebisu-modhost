//! Text as the rules see it. They were written for Python's `re`, whose words,
//! digits and spaces differ a little from those of the Rust engines; a
//! [`Pattern`] evens that out, so that a rule means the same here.

use std::{
    borrow::Cow,
    cell::Cell,
    ops::Range,
    path::Path,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use fancy_regex::RegexBuilder;

use crate::{Error, Result};

/// Steps after which a pattern gives up on a text. Documents of the gallery are
/// untrusted, so none may keep the host busy.
const PATIENCE: usize = 5_000_000;

/// The first patterns that could not be read or gave up, for the tests.
static FAULTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
const MOST_FAULTS: usize = 100;
/// How often a pattern gave up or was broken, on any thread.
static FAULT_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Compared before and after some work, it tells whether something may have been
/// missed.
pub fn fault_count() -> usize {
    FAULT_COUNT.load(Ordering::Relaxed)
}

pub fn faults() -> Vec<String> {
    FAULTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn fault(pattern: &str) {
    FAULT_COUNT.fetch_add(1, Ordering::Relaxed);
    let mut faults = FAULTS.lock().unwrap_or_else(PoisonError::into_inner);
    if faults.len() < MOST_FAULTS {
        faults.push(pattern.to_owned());
    }
}

thread_local! {
    /// When the work on this thread has to be over.
    static END: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Does work that a stranger's texts could make endless. After `time` no pattern
/// finds anything any more, so it comes to its end soon; what it made is worth
/// nothing then and is thrown away.
pub fn within<T>(time: Duration, work: impl FnOnce() -> T) -> Result<T> {
    let end = Instant::now() + time;
    let outer = END.get();
    END.set(Some(outer.map_or(end, |outer| outer.min(end))));
    let made = work();
    let is_late = is_over();
    END.set(outer);
    if is_late {
        Err(Error::TooSlow)
    } else {
        Ok(made)
    }
}

/// Whether the time is up. Loops that use no pattern have to ask.
pub fn is_over() -> bool {
    END.get().is_some_and(|end| Instant::now() > end)
}

/// Declares patterns that live as long as the program.
macro_rules! patterns {
    ($($(#[$note:meta])* $name:ident = $text:expr;)+) => {
        $($(#[$note])* static $name: std::sync::LazyLock<$crate::place::text::Pattern> =
            std::sync::LazyLock::new(|| $crate::place::text::Pattern::new($text));)+

        /// For the test that all of them can be read: a broken one only matches
        /// nothing.
        #[cfg(test)]
        pub(crate) fn broken_patterns() -> Vec<&'static str> {
            let mut broken = Vec::new();
            $(if $name.is_broken() {
                broken.push(stringify!($name));
            })+
            broken
        }
    };
}
pub(crate) use patterns;

/// What looks around or back needs an engine that tries one way after the other.
const LOOKS_AROUND: [&str; 6] = ["(?=", "(?!", "(?<=", "(?<!", r"\1", r"\2"];

enum Engine {
    /// Takes as long as the text, whatever the text.
    Steady(regex::Regex),
    /// Can take much longer, and gives up then.
    Patient(fancy_regex::Regex),
}

impl Engine {
    fn new(pattern: &str) -> Option<Self> {
        let is_plain = !LOOKS_AROUND.iter().any(|part| pattern.contains(part));
        let steady = is_plain.then(|| regex::Regex::new(pattern).ok()).flatten();
        steady.map(Self::Steady).or_else(|| {
            let built = RegexBuilder::new(pattern).backtrack_limit(PATIENCE).build();
            Some(Self::Patient(built.ok()?))
        })
    }
}

/// A compiled pattern. One that cannot be read matches nothing.
pub struct Pattern(Option<Engine>);

/// A text as the engines see it, for one that is searched many times.
pub struct Seen<'t>(Cow<'t, str>);

impl<'t> Seen<'t> {
    pub fn new(text: &'t str) -> Self {
        Self(as_python(text))
    }
}

/// The groups of a match, as places in the text it was found in.
pub struct Groups<'t> {
    text: &'t str,
    places: Vec<Option<Range<usize>>>,
}

impl<'t> Groups<'t> {
    pub fn get(&self, group: usize) -> Option<&'t str> {
        self.place(group).map(|place| &self.text[place])
    }

    /// The group, or nothing if it took no part.
    pub fn text(&self, group: usize) -> &'t str {
        self.get(group).unwrap_or_default()
    }

    pub fn place(&self, group: usize) -> Option<Range<usize>> {
        self.places.get(group).cloned().flatten()
    }

    pub fn all(&self) -> Range<usize> {
        self.place(0).unwrap_or_default()
    }
}

impl Pattern {
    pub fn new(text: impl AsRef<str>) -> Self {
        let engine = Engine::new(text.as_ref());
        if engine.is_none() {
            fault(text.as_ref());
        }
        Self(engine)
    }

    #[cfg(test)]
    pub fn is_broken(&self) -> bool {
        self.0.is_none()
    }

    /// Without regard to upper and lower case.
    pub fn any_case(text: &str) -> Self {
        Self::new(format!("(?i){text}"))
    }

    /// The whole text has to match.
    pub fn whole(text: &str) -> Self {
        Self::new(format!(r"\A(?:{text})\z"))
    }

    pub fn find(&self, text: &str) -> Option<Range<usize>> {
        self.find_from(&Seen::new(text), 0)
    }

    pub fn find_from(&self, seen: &Seen<'_>, start: usize) -> Option<Range<usize>> {
        if is_over() {
            return None;
        }
        match self.0.as_ref()? {
            Engine::Steady(regex) => Some(regex.find_at(&seen.0, start)?.range()),
            Engine::Patient(regex) => match regex.find_from_pos(&seen.0, start) {
                Ok(found) => found.map(|found| found.range()),
                Err(_) => {
                    fault(regex.as_str());
                    None
                }
            },
        }
    }

    pub fn is_in(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    pub fn groups<'t>(&self, text: &'t str) -> Option<Groups<'t>> {
        self.every(text, 1).pop()
    }

    /// All matches that do not overlap.
    pub fn all<'t>(&self, text: &'t str) -> Vec<Groups<'t>> {
        self.every(text, usize::MAX)
    }

    fn every<'t>(&self, text: &'t str, most: usize) -> Vec<Groups<'t>> {
        let Some(engine) = self.0.as_ref().filter(|_| !is_over()) else {
            return Vec::new();
        };
        let seen = as_python(text);
        let mut every = Vec::new();
        match engine {
            Engine::Steady(regex) => {
                for captures in regex.captures_iter(&seen).take(most) {
                    let places = captures.iter();
                    let places = places.map(|group| group.map(|found| found.range()));
                    let places = places.collect();
                    every.push(Groups { text, places });
                    if is_over() {
                        break;
                    }
                }
            }
            Engine::Patient(regex) => {
                for captures in regex.captures_iter(&seen).take(most) {
                    let Ok(captures) = captures else {
                        fault(regex.as_str());
                        break;
                    };
                    // Each may have taken long.
                    if is_over() {
                        break;
                    }
                    let places = (0..captures.len())
                        .map(|group| captures.get(group).map(|found| found.range()))
                        .collect();
                    every.push(Groups { text, places });
                }
            }
        }
        every
    }

    pub fn replace(&self, text: &str, with: impl Fn(&Groups) -> String) -> String {
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for groups in self.all(text) {
            let place = groups.all();
            out.push_str(&text[done..place.start]);
            out.push_str(&with(&groups));
            done = place.end;
        }
        out.push_str(&text[done..]);
        out
    }

    pub fn split<'t>(&self, text: &'t str) -> Vec<&'t str> {
        let mut parts = Vec::new();
        let mut done = 0;
        for groups in self.all(text) {
            let place = groups.all();
            parts.push(&text[done..place.start]);
            done = place.end;
        }
        parts.push(&text[done..]);
        parts
    }
}

/// A name inside a pattern, taken literally.
pub fn literal(name: &str) -> String {
    fancy_regex::escape(name).into_owned()
}

/// The text with every character that Python and the engine disagree about
/// replaced by one of the same length that both see as Python does. So places
/// in it are places in the text.
fn as_python(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| stand_in(c).is_some()) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.chars().map(|c| stand_in(c).unwrap_or(c)).collect())
}

fn stand_in(c: char) -> Option<char> {
    if c.is_ascii() {
        // Spaces for Python only. The vertical tab is one for both.
        return ('\u{1c}'..='\u{1f}').contains(&c).then_some('\u{b}');
    }
    let engine = is_engine_word(c);
    let python = c.is_alphanumeric() && !is_letter_like_mark(c);
    if engine == python {
        return None;
    }
    let (word, other) = match c.len_utf8() {
        2 => ('ª', '¦'),
        3 => ('一', '※'),
        _ => ('𠀀', '🌀'),
    };
    Some(if python { word } else { other })
}

/// Whether the engine counts it as `\w`: letters, marks, digits, connectors.
fn is_engine_word(c: char) -> bool {
    use std::sync::LazyLock;
    static WORD: LazyLock<Option<regex::Regex>> =
        LazyLock::new(|| regex::Regex::new(r"\A\w\z").ok());
    let mut buffer = [0; 4];
    let text = c.encode_utf8(&mut buffer);
    // The usual letters of the gallery's languages without asking.
    if matches!(c, 'À'..='Ö' | 'Ø'..='ö' | 'ø'..='ʯ' | 'Α'..='Ω' | 'α'..='ω' | 'А'..='я' | 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='鿿' | '가'..='힣')
    {
        return true;
    }
    if matches!(c, '\u{2010}'..='\u{203e}' | '\u{2041}'..='\u{2053}' | '\u{2190}'..='\u{23ff}' | '\u{2500}'..='\u{2bff}' | '\u{3000}'..='\u{3004}' | '\u{3008}'..='\u{3020}' | '\u{ff01}'..='\u{ff0f}' | '\u{1f300}'..='\u{1faff}')
    {
        return false;
    }
    WORD.as_ref().is_some_and(|word| word.is_match(text))
}

/// `char::is_alphanumeric` counts some marks and symbols as letters; Python's
/// `str.isalnum` counts none.
fn is_letter_like_mark(c: char) -> bool {
    use std::sync::LazyLock;
    static MARK: LazyLock<Option<regex::Regex>> =
        LazyLock::new(|| regex::Regex::new(r"\A[\p{M}\p{S}]\z").ok());
    if !c.is_alphabetic()
        || matches!(c, 'À'..='ʯ' | 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='鿿' | '가'..='힣')
    {
        return false;
    }
    let mut buffer = [0; 4];
    let text = c.encode_utf8(&mut buffer);
    MARK.as_ref().is_some_and(|mark| mark.is_match(text))
}

/// Without the spaces at both ends.
pub fn strip(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// At most this many characters from the start.
pub fn head(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

/// At most this many characters from the end.
pub fn tail(text: &str, count: usize) -> &str {
    match text.char_indices().rev().nth(count.saturating_sub(1)) {
        Some((start, _)) if count > 0 => &text[start..],
        None if count > 0 => text,
        _ => "",
    }
}

pub fn length(text: &str) -> usize {
    text.chars().count()
}

/// The start of a document. The longest of the gallery has 212 KB, and what comes
/// after so much is nothing that a person would have read.
pub fn read_doc(path: &Path) -> Option<String> {
    let bytes = crate::disk::read_start(path, MOST_OF_A_DOC)?;
    Some(even_lines(String::from_utf8_lossy(&bytes).into_owned()))
}

const MOST_OF_A_DOC: u64 = 300 << 10;

/// A text file. Broken characters become U+FFFD, line ends become `\n`.
pub fn read(path: &Path) -> Option<String> {
    let bytes = crate::disk::read_untrusted(path)?;
    Some(even_lines(String::from_utf8_lossy(&bytes).into_owned()))
}

pub fn even_lines(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
