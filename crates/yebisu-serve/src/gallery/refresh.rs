//! `yebisu-modhost refresh`: asks for a newer index, reads entries that are new,
//! tries their mods where that can do no harm, and writes down what came of it.
//!
//! Nobody approved this code yet, so it runs only inside an isolation that keeps
//! it from the person's files, programs and network: bubblewrap on Linux, or a
//! program the person names. Without one, entries are read and not run.

use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use yebisu_gallery::{
    index::{Listed, Listing},
    install::{Docking, Home, Record},
    place::Kind,
    read_json, remove,
    setup::settings::app_home::IPADS,
    shorten, write_json,
};

use super::{
    entry::{Look, Reader},
    words,
};
use crate::{Result, isolation::Isolation, places::Places, seed};

/// Entries in one go. Most of the time only a few are new.
pub const USUAL: usize = 25;
/// Mods of one entry that are tried.
const MOST_MODS: usize = 12;
/// One that failed, perhaps for want of a network, is tried again after a day.
const AGAIN: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Its files could not be fetched or read.
    #[default]
    Unread,
    /// It has nothing that can be installed.
    Empty,
    /// Read, not run.
    Read,
    /// All its mods loaded.
    Works,
    Fails,
}

/// What came of one entry, at one commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trial {
    pub commit: String,
    pub hash: String,
    /// Seconds since 1970.
    pub at: u64,
    pub outcome: Outcome,
    pub text: String,
}

pub type Tries = BTreeMap<String, Trial>;

/// For the list.
impl fmt::Display for Trial {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.outcome {
            Outcome::Works => write!(out, "Loads. {}", self.text),
            Outcome::Fails => write!(out, "Fails: {}", self.text),
            Outcome::Read => write!(out, "Not run yet. {}", self.text),
            Outcome::Empty => out.write_str("Has nothing to install."),
            Outcome::Unread => write!(out, "Could not be read: {}", self.text),
        }
    }
}

pub fn read(places: &Places) -> Tries {
    read_json(&places.tries()).unwrap_or_default()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// Entries that were not tried at their commit, those whose repositories changed
/// last first.
fn new_ones<'l>(listing: &'l Listing, tries: &Tries, now: u64) -> Vec<&'l Listed> {
    let is_new = |entry: &&Listed| {
        tries.get(&entry.key).is_none_or(|trial| {
            trial.commit != entry.commit
                || trial.outcome == Outcome::Unread && now.saturating_sub(trial.at) > AGAIN
        })
    };
    let mut new: Vec<&Listed> = listing.entries.iter().filter(is_new).collect();
    new.sort_by(|one, other| (&other.pushed, &one.key).cmp(&(&one.pushed, &other.key)));
    new
}

pub struct Options {
    pub most: usize,
    /// Only these, whether they are new or not.
    pub keys: Vec<String>,
    pub isolation: Option<Isolation>,
}

/// Returns how many entries were tried. `say` gets a line for each.
pub fn refresh(
    places: &Places,
    reader: &Reader,
    options: &Options,
    say: &dyn Fn(&str),
) -> Result<usize> {
    let listing = reader.renew()?;
    if let Some(problem) = &listing.problem {
        say(&format!("no newer index: {problem}"));
    }
    let tries = read(places);
    let chosen: Vec<&Listed> = if options.keys.is_empty() {
        let new = new_ones(&listing, &tries, now());
        say(&format!(
            "{} entries, index of {}; {} not tried yet",
            listing.entries.len(),
            listing.made,
            new.len()
        ));
        new.into_iter().take(options.most).collect()
    } else {
        let keys = options.keys.iter();
        keys.filter_map(|key| listing.find(key)).collect()
    };
    let version = crate::herdr_version(places);
    for entry in &chosen {
        let trial = try_out(places, reader, options, &version, entry);
        say(&format!("{}: {trial}", entry.key));
        // After each one, so that nothing is lost, and from the file, which
        // another run may have changed.
        let mut tries = read(places);
        tries.insert(entry.key.clone(), trial);
        tries.retain(|key, _| listing.find(key).is_some());
        write_json(&places.tries(), &tries)?;
    }
    Ok(chosen.len())
}

fn try_out(
    places: &Places,
    reader: &Reader,
    options: &Options,
    version: &str,
    entry: &Listed,
) -> Trial {
    let mut trial = Trial {
        commit: entry.commit.clone(),
        at: now(),
        ..Trial::default()
    };
    let result = reader.look(entry.clone(), None, &|_| {}).and_then(|look| {
        trial.hash.clone_from(&look.hash);
        if look.plan.mods.is_empty() && look.plan.layouts.is_empty() {
            return Ok((Outcome::Empty, String::new()));
        }
        run(places, reader, options.isolation.as_ref(), version, &look)
    });
    (trial.outcome, trial.text) = match result {
        Ok((outcome, text)) => (outcome, shorten(&text, 400)),
        Err(error) => (Outcome::Unread, shorten(&error.to_string(), 400)),
    };
    trial
}

/// A folder that goes away again.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = remove(&self.0);
    }
}

/// Installs the entry into an app home of its own and lets Herdr load each of its
/// mods there.
fn run(
    places: &Places,
    reader: &Reader,
    isolation: Option<&Isolation>,
    version: &str,
    look: &Look,
) -> Result<(Outcome, String)> {
    let scratch = Scratch(places.state.join(format!("try-{}", std::process::id())));
    remove(&scratch.0)?;
    let app = scratch.0.join(IPADS);
    seed::seed(&app, version)?;
    let record = Home::new(&app).install(&look.plan, &reader.shipped, Docking::Never)?;
    let way = way_in(look, &record);
    let Some(isolation) = isolation else {
        return Ok((Outcome::Read, way));
    };
    let mut failed = Vec::new();
    for one in record.mods.values().take(MOST_MODS) {
        if let Err(why) = isolation.check(places, &scratch.0, &app.join("mods").join(&one.to))? {
            failed.push(format!("{}: {why}", one.to));
        }
    }
    if failed.is_empty() {
        return Ok((Outcome::Works, way));
    }
    Ok((Outcome::Fails, failed.join("; ")))
}

fn way_in(look: &Look, record: &Record) -> String {
    match record.entries.first() {
        Some(way) => format!("{}.", words::way(way)),
        None if look.entry.kind == Kind::Mod => "It shows nothing by itself.".to_owned(),
        None => "It has no layout.".to_owned(),
    }
}

/// The program that keeps untried code away from everything.
pub fn isolation(named: Option<&Path>, path: &std::ffi::OsStr) -> Option<Isolation> {
    named.map_or_else(
        || Isolation::find(path),
        |program| Some(Isolation::Named(program.to_owned())),
    )
}

#[cfg(test)]
#[path = "refresh_tests.rs"]
mod tests;
