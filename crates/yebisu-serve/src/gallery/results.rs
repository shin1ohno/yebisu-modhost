//! Making the texts that the steps of an entry left right for the person's folders. The
//! steps had a home folder of their own, where Herdr's usual path led to the iPad's folder.
//! In the person's home folder that path is the desktop app's, and nobody may look into the
//! folder of the steps. So every text names the places where things come to lie, and what
//! an agent starts is started for the iPad's window.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};
use yebisu_gallery::setup::settings::app_home::{IPADS, USUAL, called, is_document, led};

use super::{
    entry::Look,
    journal::{parsed, written},
    made::{BINS, Found, is_shared},
    runner::Runner,
    started,
};
use crate::{Error, Result, places::Places};

/// The longest text that is looked at.
const MOST_BYTES: u64 = 16 << 20;
/// Files that are looked at after the steps of one entry.
const MOST_FILES: usize = 300_000;
/// Folders with nothing that a program of the entry says about folders of Herdr's.
const SKIPPED: [&str; 6] = [
    ".cache",
    ".git",
    ".rustup",
    "__pycache__",
    "registry",
    "target",
];
/// Where npm puts the packages that it installs for the user.
const PACKAGES: &str = ".local/lib/node_modules";

pub(super) struct Results<'a> {
    places: &'a Places,
    runner: &'a Runner,
    /// The folder of the version.
    built: &'a Path,
    /// The home folder of the steps, as they can have written it down.
    homes: Vec<String>,
    /// What comes into the person's home folder, by its path there.
    comes: Vec<&'a str>,
    programs: BTreeSet<&'a str>,
    /// The mods in the copy of the repository, and where they are installed.
    mods: Vec<(String, String)>,
    /// Their folders in Herdr's by the names of the entry, and those that they have here.
    names: Vec<(String, String)>,
    /// Programs that one of the texts names in the home folder.
    named: RefCell<BTreeSet<String>>,
}

impl<'a> Results<'a> {
    pub fn new(
        places: &'a Places,
        runner: &'a Runner,
        built: &'a Path,
        look: &Look,
        found: &'a Found,
    ) -> Self {
        let home = built.join("home");
        let real = home.canonicalize().unwrap_or_else(|_| home.clone());
        let mut homes: Vec<String> = [real, home]
            .iter()
            .map(|home| home.to_string_lossy().into_owned())
            .collect();
        homes.dedup();
        let own = look
            .plan
            .mods
            .iter()
            .filter(|(_, of)| of.repository.is_none());
        let mods = own.filter_map(|(name, of)| {
            let below = of.folder.strip_prefix(&of.root).ok()?;
            let from = built.join("work").join(below);
            let to = places.app.join("mods").join(look.name_here(name));
            // A mod can be the whole repository, which has more than that.
            let has_name = !below.as_os_str().is_empty();
            has_name.then(|| {
                [from, to]
                    .map(|path| path.to_string_lossy().into_owned())
                    .into()
            })
        });
        let names = look.names.iter().filter(|(name, here)| name != here);
        let names = names.map(|(name, here)| {
            [name, here]
                .map(|name| format!("herdr-app/mods/{name}"))
                .into()
        });
        Self {
            mods: mods.collect(),
            names: names.collect(),
            places,
            runner,
            built,
            homes,
            comes: found.left.iter().map(|left| left.path.as_str()).collect(),
            programs: found.programs.keys().map(String::as_str).collect(),
            named: RefCell::default(),
        }
    }

    /// Goes through all of them. Returns the programs that are for terminals too, because
    /// they talk to Herdr's window or a text in the home folder names them there.
    pub fn lead(self, found: &Found) -> Result<BTreeSet<String>> {
        for folder in ["home", "work", "others"] {
            self.folder(&self.built.join(folder))?;
        }
        let bins = BINS.map(|bin| self.built.join("home").join(bin));
        let talk = found.programs.iter();
        let talk = talk.filter(|(_, path)| talks(path, &bins));
        let mut apart: BTreeSet<String> = talk.map(|(name, _)| name.clone()).collect();
        apart.append(&mut self.named.into_inner());
        Ok(apart)
    }

    fn folder(&self, top: &Path) -> Result<()> {
        let mut open = vec![top.to_owned()];
        let mut count = 0;
        while let Some(folder) = open.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten() {
                let entry = entry?;
                count += 1;
                if count > MOST_FILES {
                    return Err(Error::Refused(format!(
                        "they made more than {MOST_FILES} files"
                    )));
                }
                if count.is_multiple_of(256) && self.runner.is_ended() {
                    return Err(Error::Refused("it was stopped".to_owned()));
                }
                let (kind, path) = (entry.file_type()?, entry.path());
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if kind.is_dir() {
                    let is_skipped = SKIPPED.contains(&&*name)
                        || name == "node_modules" && !path.ends_with(PACKAGES);
                    if !is_skipped {
                        open.push(path);
                    }
                } else if kind.is_file() {
                    self.file(&path, path.strip_prefix(top).unwrap_or(&path))?;
                }
            }
        }
        Ok(())
    }

    /// Writes one file anew if it has to say something else. A file of the person that a
    /// script got a copy of keeps what was in it: only what came in is the entry's.
    fn file(&self, path: &Path, below: &Path) -> Result<()> {
        let Some(text) = text_of(path) else {
            return Ok(());
        };
        self.note_programs(&text, path);
        let is_settings = self.is_settings(path, &text);
        let seen = self.built.join("seen").join(below);
        let seen = path
            .starts_with(self.built.join("home"))
            .then(|| text_of(&seen));
        let new = match seen.flatten() {
            Some(seen) => self.added(&seen, &text, is_settings),
            None if is_settings => self.added("", &text, true),
            None if is_document(below) => self.homeward(&text),
            None => {
                let all = self.all(&text);
                let is_home = path.starts_with(self.built.join("home"));
                let now = all.as_deref().unwrap_or(&text);
                let apart = is_home.then(|| started::in_service(self.places, path, now));
                apart.flatten().or(all)
            }
        };
        if let Some(new) = new.filter(|new| *new != text) {
            // In its place, so that it keeps its rights.
            let about = fs::metadata(path)?.permissions();
            yebisu_gallery::write(path, new.as_bytes())?;
            fs::set_permissions(path, about)?;
        }
        Ok(())
    }

    /// Takes note of the programs that a text of the home folder wants to find there. What
    /// an agent reads names them alone. A mod is started by the window.
    fn note_programs(&self, text: &str, path: &Path) {
        let home = self.built.join("home");
        if !path.starts_with(&home) || path.starts_with(home.join(IPADS)) {
            return;
        }
        let is_told = path.extension().is_some_and(|end| end == "md");
        let names = self.programs.iter().filter(|name| {
            let is_word = |(at, _): (usize, &str)| {
                let ends = [
                    text[..at].chars().next_back(),
                    text[at + name.len()..].chars().next(),
                ];
                let is_part = |c: char| c.is_alphanumeric() || "_-./".contains(c);
                !ends.into_iter().flatten().any(is_part)
            };
            text.contains(&format!("{}/{name}", BINS[0]))
                || is_told && text.match_indices(**name).any(is_word)
        });
        let names: Vec<String> = names.map(|name| (*name).to_owned()).collect();
        self.named.borrow_mut().extend(names);
    }

    /// Whether it has what an agent starts. Each agent has a file of its own for that.
    fn is_settings(&self, path: &Path, text: &str) -> bool {
        const STARTED: [&str; 3] = ["hooks", "mcpServers", "statusLine"];
        let home = self.built.join("home");
        let is_there = path.starts_with(&home) && !path.starts_with(home.join(IPADS));
        is_there
            && path.extension().is_some_and(|end| end == "json")
            && parsed(text).is_ok_and(|all| STARTED.iter().any(|key| all.contains_key(*key)))
    }

    fn all(&self, text: &str) -> Option<String> {
        let home = self.homeward(text);
        let now = home.as_deref().unwrap_or(text);
        let led = led(now);
        let now = led.as_deref().unwrap_or(now);
        let mut named: Option<String> = None;
        for (own, here) in &self.names {
            let to = |path: &str| Some(format!("{here}{path}"));
            named = replaced(named.as_deref().unwrap_or(now), own, &to).or(named);
        }
        let now = named.as_deref().unwrap_or(now);
        let herdr = self.places.herdr_for_ipad();
        let called = called(now, &herdr.to_string_lossy());
        called.or(named).or(led).or(home)
    }

    /// Only the parts of `made` that `seen` has not.
    fn added(&self, seen: &str, made: &str, is_settings: bool) -> Option<String> {
        if let [Ok(old), Ok(new)] = [seen, made].map(parsed) {
            let mut known = BTreeSet::new();
            strings(&old.into(), &mut known);
            let new = self.object(&new, &known, is_settings);
            return written(&new, made)
                .ok()
                .filter(|_| self.is_changed(made, &new));
        }
        let known: BTreeSet<&str> = seen.lines().collect();
        let lines = made.split_inclusive('\n').map(|line| {
            let bare = line.trim_end_matches(['\n', '\r']);
            let new = (!known.contains(bare)).then(|| self.all(line));
            new.flatten().unwrap_or_else(|| line.to_owned())
        });
        Some(lines.collect())
    }

    fn is_changed(&self, made: &str, new: &Map<String, Value>) -> bool {
        parsed(made).is_ok_and(|old| old != *new)
    }

    fn object(
        &self,
        all: &Map<String, Value>,
        known: &BTreeSet<String>,
        is_settings: bool,
    ) -> Map<String, Value> {
        let mut out: Map<String, Value> = all
            .iter()
            .map(|(key, value)| (key.clone(), self.value(value, known, is_settings)))
            .collect();
        let front = self.places.for_ipad().to_string_lossy().into_owned();
        let leads = |text: &str| text.contains('/') || text.contains("herdr-app");
        let is_new = |value: &Value| value.as_str().is_some_and(|text| !known.contains(text));
        if !is_settings || !all.get("command").is_some_and(is_new) {
            return out;
        }
        match (out.get("command").cloned(), out.get("args").cloned()) {
            // A server: what it is started with are words already.
            (Some(Value::String(command)), Some(Value::Array(mut args)))
                if command != front
                    && (leads(&command)
                        || args.iter().any(|one| one.as_str().is_some_and(leads))) =>
            {
                args.insert(0, command.into());
                out.insert("command".to_owned(), front.into());
                out.insert("args".to_owned(), args.into());
            }
            // One that starts what the person had starts that as they had it.
            (Some(Value::String(command)), None)
                if leads(&command) && !has_known(&command, known) =>
            {
                let command = started::in_front(self.places, &command);
                out.insert("command".to_owned(), command.into());
            }
            _ => {}
        }
        out
    }

    fn value(&self, value: &Value, known: &BTreeSet<String>, is_settings: bool) -> Value {
        match value {
            Value::String(text) if !known.contains(text) => {
                // What the person had can be a part of it.
                let mut out = String::new();
                let mut rest = text.as_str();
                while let Some((at, old)) = first_known(rest, known) {
                    let before = &rest[..at];
                    out += &self.all(before).unwrap_or_else(|| before.to_owned());
                    out += old;
                    rest = &rest[at + old.len()..];
                }
                out += &self.all(rest).unwrap_or_else(|| rest.to_owned());
                out.into()
            }
            Value::Array(all) => {
                let all = all.iter();
                all.map(|value| self.value(value, known, is_settings))
                    .collect()
            }
            Value::Object(all) => self.object(all, known, is_settings).into(),
            other => other.clone(),
        }
    }

    /// Paths of the folder of the steps as the person has them. What only a program of the
    /// entry needs is nowhere else, so its path stays.
    fn homeward(&self, text: &str) -> Option<String> {
        let mut now: Option<String> = None;
        let home = self.places.home.to_string_lossy();
        for own in &self.homes {
            let to = |path: &str| self.comes(path).map(|path| format!("{home}{path}"));
            let new = replaced(now.as_deref().unwrap_or(text), own, &to);
            now = new.or(now);
        }
        for (own, here) in &self.mods {
            let to = |path: &str| Some(format!("{here}{path}"));
            let new = replaced(now.as_deref().unwrap_or(text), own, &to);
            now = new.or(now);
        }
        now
    }

    /// The path in the person's home folder of what has this one in that of the steps, if
    /// it comes there.
    fn comes(&self, path: &str) -> Option<String> {
        let bare = path.trim_start_matches('/').trim_end_matches(['/', '.']);
        let is_in = |path: &str, folder: &str| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        if let Some((folder, name)) = bare.rsplit_once('/')
            && BINS.contains(&folder)
            && self.programs.contains(name)
        {
            self.named.borrow_mut().insert(name.to_owned());
            return Some(format!("/{}/{name}", BINS[0]));
        }
        let mut all = self.comes.iter();
        let is_there = bare.is_empty()
            || is_shared(bare)
            || is_in(bare, IPADS)
            || is_in(bare, USUAL)
            || all.any(|come| is_in(bare, come) || is_in(come, bare))
            || self.places.home.join(bare).symlink_metadata().is_ok();
        is_there.then(|| path.to_owned())
    }
}

/// The text with every path in the folder `own` replaced by what `to` makes of the rest of
/// it. Nothing if none is.
fn replaced(text: &str, own: &str, to: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    const ENDS: &str = "\"'`:;,()[]{}<>|&$\\*?#!";
    let mut out = String::new();
    let mut done = 0;
    for (at, _) in text.match_indices(own) {
        let rest = &text[at + own.len()..];
        let end = rest.find(|c: char| c.is_whitespace() || ENDS.contains(c));
        let path = &rest[..end.unwrap_or(rest.len())];
        let new = to(path).filter(|_| path.is_empty() || path.starts_with('/'));
        if let Some(new) = new {
            out += &text[done..at];
            out += &new;
            done = at + own.len() + path.len();
        }
    }
    out += &text[done..];
    (done > 0).then_some(out)
}

/// The first command or path of the person in a text, and the longest at that place.
fn first_known<'a>(text: &str, known: &'a BTreeSet<String>) -> Option<(usize, &'a str)> {
    let all = known
        .iter()
        .filter(|old| old.len() > 4 && old.contains(['/', ' ']));
    let all = all.filter_map(|old| Some((text.find(old.as_str())?, old.as_str())));
    all.min_by_key(|(at, old)| (*at, usize::MAX - old.len()))
}

fn has_known(text: &str, known: &BTreeSet<String>) -> bool {
    first_known(text, known).is_some()
}

fn strings(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::String(text) => drop(out.insert(text.clone())),
        Value::Array(all) => all.iter().for_each(|one| strings(one, out)),
        Value::Object(all) => all.values().for_each(|one| strings(one, out)),
        _ => {}
    }
}

/// The text of a plain file that is not a link.
fn text_of(path: &Path) -> Option<String> {
    let about = fs::symlink_metadata(path).ok()?;
    if !about.is_file() || about.len() > MOST_BYTES {
        return None;
    }
    String::from_utf8(fs::read(path).ok()?).ok()
}

/// Whether a program has to do with Herdr's window or folder. A script can leave that to one
/// that lies beside it. In `bins` are programs that have nothing to do with each other.
pub(super) fn talks(program: &Path, bins: &[PathBuf]) -> bool {
    const MOST_BESIDE: usize = 200;
    let names = |path: &Path| {
        const WORDS: [&[u8]; 2] = [b"HERDR_APP_HOME", b"herdr-app"];
        let bytes = fs::read(path).unwrap_or_default();
        let has = |word: &&[u8]| bytes.windows(word.len()).any(|part| part == *word);
        WORDS.iter().any(has)
    };
    let real = program
        .canonicalize()
        .unwrap_or_else(|_| program.to_owned());
    if names(&real) {
        return true;
    }
    let folder = real.parent().unwrap_or(&real);
    if text_of(&real).is_none() || bins.iter().any(|bin| is_same_path(bin, folder)) {
        return false;
    }
    let beside = fs::read_dir(folder).into_iter().flatten().flatten();
    let beside = beside.take(MOST_BESIDE).map(|one| one.path());
    let mut beside = beside.filter(|path| !is_document(path) && text_of(path).is_some());
    beside.any(|path| names(&path))
}

fn is_same_path(one: &Path, other: &Path) -> bool {
    one.canonicalize().is_ok_and(|one| one == other)
}

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;
