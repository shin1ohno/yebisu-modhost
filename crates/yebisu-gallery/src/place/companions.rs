//! Repositories that an entry's own files name as the home of its parts. They need
//! not be in the gallery.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde_json::Value;

use super::{
    docs::whole_name,
    files::names,
    plan::Entry,
    text::{self, patterns},
};

patterns! {
    LINK = r"(?i)github\.com[/:]([\w-]+)/([\w.-]*[\w-])(?:/(?:tree|blob|archive|commit)/(\w[\w./-]*))?";
    ADDRESS = r"https?:\S+";
}

/// The longest file that is looked into.
const MOST_BYTES: u64 = 300_000;
/// Repositories that are asked for one name.
const MOST: usize = 3;

/// Words that every name here has.
const COMMON: [&str; 6] = ["herdr", "app", "mod", "mods", "ui", ""];

/// A repository the entry's files name.
#[derive(Default)]
struct Named {
    /// The commit, branch or tag of the link.
    reference: Option<String>,
    /// The file that names it.
    file: String,
    /// The names a list in that file holds.
    listed: BTreeSet<String>,
}

pub struct Companion {
    /// `owner/repository`, in small letters.
    pub repository: String,
    pub reference: Option<String>,
    pub file: String,
}

fn listed(text: &str) -> BTreeSet<String> {
    let value: Option<Value> = serde_json::from_str(text).ok();
    let names = match value.as_ref().and_then(|value| value.get("mods")) {
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
        Some(Value::Object(names)) => names.keys().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    names.into_iter().map(str::to_owned).collect()
}

/// All repositories that the files of an entry name.
pub struct Companions(BTreeMap<String, Named>);

fn read(entry: Entry<'_>, base: &Path) -> BTreeMap<String, Named> {
    let mut out: BTreeMap<String, Named> = BTreeMap::new();
    let folders = [base, entry.root];
    let count = if base == entry.root { 1 } else { 2 };
    for folder in folders.into_iter().take(count) {
        for file in names(folder) {
            let path = folder.join(&file);
            let low = file.to_lowercase();
            let is_told = [".md", ".json", ".txt"]
                .iter()
                .any(|end| low.ends_with(end))
                && !["package-lock.json", "mod.json"].contains(&file.as_str());
            let is_short = fs::symlink_metadata(&path)
                .is_ok_and(|about| about.is_file() && about.len() <= MOST_BYTES);
            if !is_told || !is_short {
                continue;
            }
            let text = text::read(&path).unwrap_or_default();
            let listed = if file.ends_with(".json") {
                listed(&text)
            } else {
                BTreeSet::new()
            };
            for link in LINK.all(&text) {
                let name = link.text(2);
                let name = name.strip_suffix(".git").unwrap_or(name);
                let repository = format!("{}/{name}", link.text(1)).to_lowercase();
                if repository.replace('/', "__") == entry.repository {
                    continue;
                }
                let named = out.entry(repository).or_default();
                let reference = reference(link.text(0), link.text(3));
                named.reference = named.reference.take().or(reference);
                if named.file.is_empty() || !listed.is_empty() && named.listed.is_empty() {
                    named.file.clone_from(&file);
                }
                named.listed.extend(listed.iter().cloned());
            }
        }
    }
    out
}

/// What a link says about the version, unless it is the newest one.
fn reference(link: &str, name: &str) -> Option<String> {
    let name = name.trim_end_matches(['.', '/', '-']);
    let first = name.split('/').next().unwrap_or_default();
    let is_newest = ["main", "master"].contains(&first);
    let name = if is_newest || link.to_lowercase().contains("/blob/") {
        first
    } else {
        name
    };
    (!name.is_empty() && !is_newest && !name.contains("..")).then(|| name.to_owned())
}

fn words(name: &str) -> BTreeSet<String> {
    let name = name.to_lowercase();
    let all = name.split(['-', '_', '.']);
    all.filter(|word| !COMMON.contains(word))
        .map(str::to_owned)
        .collect()
}

impl Companions {
    pub fn read(entry: Entry<'_>, base: &Path) -> Self {
        Self(read(entry, base))
    }

    /// Where the entry's own files say the mod lives, the likeliest first.
    pub fn of(&self, entry: Entry<'_>, name: &str, docs: &str) -> Vec<Companion> {
        let owner = entry.repository.split("__").next().unwrap_or_default();
        let owner = owner.to_lowercase();
        let me = whole_name(name);
        let wanted = words(name);
        let mut hits: Vec<((bool, bool, bool), Companion)> = Vec::new();
        for (repository, named) in &self.0 {
            let (by, short) = repository.split_once('/').unwrap_or_default();
            let own = words(short);
            let is_same_owner = by == owner;
            let is_own = own == wanted && !own.is_empty();
            let is_listed = named.listed.contains(name);
            let is_named = || {
                docs.split('\n').any(|line| {
                    line.to_lowercase().contains(repository)
                        && me.is_in(&ADDRESS.replace(line, |_| String::new()))
                })
            };
            let is_near = is_same_owner && (!own.is_disjoint(&wanted) || is_named());
            if is_listed || is_own || is_near {
                let companion = Companion {
                    repository: repository.clone(),
                    reference: named.reference.clone(),
                    file: named.file.clone(),
                };
                hits.push(((!is_listed, !is_own, !is_same_owner), companion));
            }
        }
        hits.sort_by(|(one, a), (other, b)| (one, &a.repository).cmp(&(other, &b.repository)));
        hits.into_iter().take(MOST).map(|(_, hit)| hit).collect()
    }
}
