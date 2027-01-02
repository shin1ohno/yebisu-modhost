//! The official index of the gallery: two files, kept on the host and asked for
//! again at most once an hour. Everything in them is untrusted.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Error, Result, disk,
    place::{self, Kind},
    program::Program,
};

/// Where the official files are.
pub const OFFICIAL: &str = "https://assets.herdr.dev";

const FRESH: Duration = Duration::from_secs(60 * 60);
/// Between two tries when the network fails.
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// Each file is about 1.6 MB with 1,900 entries.
const MOST_BYTES: u64 = 16 << 20;
const MOST_ENTRIES: usize = 50_000;
const MOST_FILES: usize = 64;
const MOST_TEXT: usize = 4_000;

/// An entry as the index has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    /// `mods:owner/repository/folder`, the owner and the repository in small
    /// letters.
    pub key: String,
    pub kind: Kind,
    /// `owner/repository` as its owner writes it.
    pub repository: String,
    /// The commit the gallery looked at.
    pub commit: String,
    /// The folder in the repository; empty for all of it.
    pub path: String,
    pub name: String,
    pub blurb: String,
    pub stars: u32,
    /// When its repository last changed, as the index writes times.
    pub pushed: String,
    pub layout_files: Vec<String>,
    pub mod_names: Vec<String>,
    pub picture: Option<String>,
}

impl Listed {
    /// `owner__repository` in small letters.
    pub fn repository_name(&self) -> String {
        self.repository.to_lowercase().replace('/', "__")
    }

    pub fn owner(&self) -> &str {
        self.repository.split('/').next().unwrap_or_default()
    }

    /// `owner/repository/folder`.
    pub fn place(&self) -> String {
        if self.path.is_empty() {
            self.repository.clone()
        } else {
            format!("{}/{}", self.repository, self.path)
        }
    }
}

/// The index as it was read last.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub entries: Vec<Listed>,
    /// When the gallery made it.
    pub made: String,
    /// Why there is no newer one, if the last try failed.
    pub problem: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Seconds since 1970.
    checked: u64,
    tried: u64,
    problem: Option<String>,
    layouts: Option<String>,
    mods: Option<String>,
}

/// Gets one file.
pub trait Fetch {
    /// Puts the file at `to`, unless it is the one with this tag. Returns its new
    /// tag, or nothing if it has not changed.
    fn get(&self, url: &str, tag: Option<&str>, to: &Path) -> Result<Option<String>>;
}

/// From a folder on this computer, for tests and for a host without a network.
#[derive(Clone, Copy, Debug, Default)]
pub struct Local;

impl Fetch for Local {
    fn get(&self, url: &str, tag: Option<&str>, to: &Path) -> Result<Option<String>> {
        let about = fs::metadata(url)?;
        let changed = about.modified()?.duration_since(UNIX_EPOCH);
        let now = format!("{}-{:?}", about.len(), changed.unwrap_or_default());
        if tag == Some(&now) {
            return Ok(None);
        }
        fs::copy(url, to)?;
        Ok(Some(now))
    }
}

/// With the program curl.
#[derive(Clone, Copy, Debug, Default)]
pub struct Curl;

impl Fetch for Curl {
    fn get(&self, url: &str, tag: Option<&str>, to: &Path) -> Result<Option<String>> {
        let headers = disk::beside(to);
        let most = MOST_BYTES.to_string();
        let mut args = vec!["-q", "--silent", "--show-error", "--fail", "--location"];
        args.extend([
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-redirs",
            "3",
        ]);
        args.extend([
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--compressed",
        ]);
        args.extend(["--max-filesize", &most, "--write-out", "%{http_code}"]);
        let known = tag.map(|tag| format!("If-None-Match: {tag}"));
        if let Some(known) = &known {
            args.extend(["--header", known]);
        }
        let program = Program::new("curl", Duration::from_secs(150)).args(args);
        let program = program
            .args([
                Path::new("--dump-header"),
                &headers,
                Path::new("--output"),
                to,
            ])
            .args(["--", url]);
        let status = program.run();
        let head = fs::read_to_string(&headers).unwrap_or_default();
        disk::remove(&headers)?;
        if status? == "304" {
            return Ok(None);
        }
        let tag = head.lines().rev().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("etag")
                .then(|| value.trim().to_owned())
        });
        Ok(Some(tag.filter(|tag| is_plain(tag)).unwrap_or_default()))
    }
}

fn is_plain(tag: &str) -> bool {
    tag.len() <= 200 && tag.chars().all(|c| c.is_ascii_graphic() || c == ' ')
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// The folder with the files.
#[derive(Clone, Debug)]
pub struct Cache {
    folder: PathBuf,
    /// The address before `/mods/index.json`.
    address: String,
}

const LISTS: [(&str, Kind); 2] = [("layouts", Kind::Layout), ("mods", Kind::Mod)];

impl Cache {
    pub fn new(folder: PathBuf, address: &str) -> Self {
        Self {
            folder,
            address: address.trim_end_matches('/').to_owned(),
        }
    }

    fn file(&self, list: &str) -> PathBuf {
        self.folder.join(format!("{list}.json"))
    }

    fn state_file(&self) -> PathBuf {
        self.folder.join("state.json")
    }

    /// Whether the last answer is an hour old, and the last try a while ago.
    pub fn is_due(&self) -> bool {
        let state: State = disk::read_json(&self.state_file()).unwrap_or_default();
        let time = now();
        time.saturating_sub(state.checked) >= FRESH.as_secs()
            && time.saturating_sub(state.tried) >= PAUSE.as_secs()
    }

    /// Whether there is an index to read.
    pub fn is_here(&self) -> bool {
        LISTS.iter().all(|(list, _)| self.file(list).exists())
    }

    /// Changes whenever [`read`](Self::read) would tell something else.
    pub fn stamp(&self) -> Option<SystemTime> {
        fs::metadata(self.state_file()).ok()?.modified().ok()
    }

    /// Asks for newer files if that [is due](Self::is_due), or `at_once`. Returns
    /// whether anything changed. A failure is remembered, not returned: what is
    /// here can still be used.
    pub fn renew(&self, fetch: &dyn Fetch, at_once: bool) -> Result<bool> {
        fs::create_dir_all(&self.folder)?;
        if !at_once && !self.is_due() {
            return Ok(false);
        }
        let mut state: State = disk::read_json(&self.state_file()).unwrap_or_default();
        let time = now();
        state.tried = time;
        let renewed = self.renew_files(fetch, &mut state);
        match &renewed {
            Ok(_) => {
                state.checked = time;
                state.problem = None;
            }
            Err(error) => state.problem = Some(error.to_string()),
        }
        disk::write_json(&self.state_file(), &state)?;
        Ok(renewed.unwrap_or_default())
    }

    fn renew_files(&self, fetch: &dyn Fetch, state: &mut State) -> Result<bool> {
        let mut is_new = false;
        for (list, kind) in LISTS {
            let file = self.file(list);
            let tag = match kind {
                Kind::Layout => &mut state.layouts,
                Kind::Mod => &mut state.mods,
            };
            let known = tag
                .as_deref()
                .filter(|tag| !tag.is_empty() && file.exists());
            let fresh = disk::beside(&file);
            let url = format!("{}/{list}/index.json", self.address);
            let got = fetch.get(&url, known, &fresh).and_then(|got| {
                if got.is_some() {
                    // Only a file that can be read takes the place of the old one.
                    read(&fresh, list, kind)?;
                    fs::rename(&fresh, &file)?;
                }
                Ok(got)
            });
            disk::remove(&fresh)?;
            if let Some(new) = got? {
                *tag = Some(new);
                is_new = true;
            }
        }
        Ok(is_new)
    }

    /// What is on this host.
    pub fn read(&self) -> Result<Listing> {
        let state: State = disk::read_json(&self.state_file()).unwrap_or_default();
        let mut listing = Listing {
            problem: state.problem,
            ..Listing::default()
        };
        for (list, kind) in LISTS {
            let file = self.file(list);
            if !file.exists() {
                return Err(Error::NoIndex(listing.problem.unwrap_or_default()));
            }
            let (entries, made) = read(&file, list, kind)?;
            listing.entries.extend(entries);
            listing.made = listing.made.max(made);
        }
        Ok(listing)
    }
}

fn read(file: &Path, list: &str, kind: Kind) -> Result<(Vec<Listed>, String)> {
    if fs::metadata(file)?.len() > MOST_BYTES {
        return Err(Error::Index("is too large"));
    }
    let value: Value = serde_json::from_slice(&fs::read(file)?)?;
    if value["schemaVersion"] != 1 {
        return Err(Error::Index("has another form than this version knows"));
    }
    let rows = value[list]
        .as_array()
        .ok_or(Error::Index("has no entries"))?;
    if rows.len() > MOST_ENTRIES {
        return Err(Error::Index("has too many entries"));
    }
    let entries: Vec<Listed> = rows
        .iter()
        .filter_map(|row| entry(row, list, kind))
        .collect();
    if entries.is_empty() {
        return Err(Error::Index("has no entries"));
    }
    let made = value["generatedAt"].as_str().unwrap_or_default();
    Ok((entries, crate::shorten(made, 40)))
}

/// An entry whose names cannot do harm in a path or on a command line.
fn entry(row: &Value, list: &str, kind: Kind) -> Option<Listed> {
    let word = |key: &str| row[key].as_str().unwrap_or_default();
    let repository = word("fullName");
    let path = word("path");
    let commit = word("headCommit");
    if !is_repository(repository) || !is_path(path) || !is_commit(commit) {
        return None;
    }
    let names = |key: &str| -> Vec<String> {
        let all = row[key].as_array().into_iter().flatten();
        let all = all.filter_map(Value::as_str).filter(|path| is_path(path));
        all.take(MOST_FILES).map(str::to_owned).collect()
    };
    let picture = Some(word("previewUrl")).filter(|url| {
        url.starts_with("https://") && url.len() < 300 && url.chars().all(|c| c.is_ascii_graphic())
    });
    Some(Listed {
        key: format!("{list}:{}/{path}", repository.to_lowercase()),
        kind,
        repository: repository.to_owned(),
        commit: commit.to_owned(),
        path: path.to_owned(),
        name: crate::shorten(word("name"), 200),
        blurb: crate::shorten(word("blurb"), MOST_TEXT),
        stars: row["stars"]
            .as_u64()
            .and_then(|stars| stars.try_into().ok())
            .unwrap_or_default(),
        pushed: crate::shorten(word("pushedAt"), 40),
        layout_files: names("layoutFiles"),
        mod_names: names("modNames"),
        picture: picture.map(str::to_owned),
    })
}

pub fn is_repository(name: &str) -> bool {
    let is_name = |part: &str, most: usize| {
        !part.is_empty()
            && part.len() <= most
            && !part.starts_with(['-', '.'])
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let is_repository =
        |part: &str| is_name(part.trim_start_matches('.'), 100) && part != "." && part != "..";
    name.split_once('/')
        .is_some_and(|(owner, name)| is_name(owner, 60) && is_repository(name))
}

pub fn is_commit(text: &str) -> bool {
    [40, 64].contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// A path that stays where it starts. Empty is fine.
fn is_path(path: &str) -> bool {
    path.is_empty()
        || path.len() <= 1000
            && !path.contains('\\')
            && !path.chars().any(char::is_control)
            && path
                .split('/')
                .all(|part| !["", ".", "..", ".git"].contains(&part))
}

/// What to list.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub kind: Option<Kind>,
    /// Words that all have to occur, in any order.
    pub words: String,
}

impl Listing {
    pub fn find(&self, key: &str) -> Option<&Listed> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// A repository's own spelling of `owner/repository` and its commit.
    pub fn repository(&self, name: &str) -> Option<(&str, &str)> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.repository.eq_ignore_ascii_case(name))?;
        Some((&entry.repository, &entry.commit))
    }

    /// Adds the mods of repositories that `index` does not know yet, where most
    /// authors have them.
    pub fn complete(&self, index: &mut place::Index) {
        let new: Vec<&Listed> = self
            .entries
            .iter()
            .filter(|entry| !entry.mod_names.is_empty())
            .filter(|entry| !index.has(&entry.repository.to_lowercase()))
            .collect();
        for entry in new {
            for name in &entry.mod_names {
                let base = entry.path.trim_end_matches('/');
                let path = format!("{base}/mods/{name}");
                let path = path.trim_start_matches('/');
                index.add(&entry.repository.to_lowercase(), path, entry.stars);
            }
        }
    }

    /// The entries a query asks for: names that start with it first, then the
    /// most starred.
    pub fn search(&self, query: &Query) -> Vec<&Listed> {
        let wanted = query.words.to_lowercase();
        let words: Vec<&str> = wanted.split_whitespace().take(16).collect();
        let is_wanted = |entry: &&Listed| {
            if query.kind.is_some_and(|kind| kind != entry.kind) {
                return false;
            }
            if words.is_empty() {
                return true;
            }
            let text = [
                &entry.name,
                &entry.repository,
                &entry.path,
                &entry.blurb,
                &entry.mod_names.join(" "),
            ]
            .map(|text| text.to_lowercase())
            .join("\n");
            words.iter().all(|word| text.contains(word))
        };
        let mut found: Vec<&Listed> = self.entries.iter().filter(is_wanted).collect();
        let rank = |entry: &Listed| {
            let name = entry.name.to_lowercase();
            match words.first() {
                None => 0,
                Some(_) if name == wanted.trim() => 0,
                Some(word) if name.starts_with(word) => 1,
                Some(word) if name.contains(word) => 2,
                Some(_) => 3,
            }
        };
        found.sort_by_cached_key(|entry| {
            let stars = std::cmp::Reverse(entry.stars);
            (
                rank(entry),
                stars,
                entry.name.to_lowercase(),
                entry.key.clone(),
            )
        });
        found
    }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
