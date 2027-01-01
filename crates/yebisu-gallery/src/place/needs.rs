//! Which other mods an entry needs, and where they are: the same repository,
//! the same owner, then the whole gallery.
//!
//! [`Index`] knows every mod folder of the gallery, so names can be looked up
//! without its files. A repository that is not on this computer is named in
//! `Plan::fetch`, never fetched here.
//!
//! In the whole gallery one repository is chosen for a missing name only if
//! 1. the entry's own documents link to it or name it ("credited", no guess), or
//! 2. it holds at least three of the missing names, and more than any other, or
//! 3. it is the only owner with a mod of that name, or holds two of the missing
//!    names and nobody else does, and the mod keeps to the window: it runs no
//!    program, opens no connection and writes no file.
//!
//! 2 and 3 go by name alone and are recorded as guesses, because they add
//! another author's code. Otherwise nothing is installed and the candidates are
//! listed. Every candidate must read the props the layout gives it.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use serde_json::Value;

use super::{
    files::is_fixture,
    plan::{Draft, Foreign, Taken},
    text::{Pattern, literal, patterns},
};
use crate::Result;

/// The mods of one plan.
const MOST_MODS: usize = 60;

const CREDITED: &str = "credited";
const ALONE: &str = "the only owner with this name";

patterns! {
    SHOWS = r#"\bmod["']?\s*:\s*["'`]([A-Za-z0-9_-]+)["'`]"#;
    OPENS = r#"mod\.open["'`]\s*,\s*\{\s*["']?name["']?\s*:\s*["'`]([\w-]+)["'`]"#;
    KEY = r#"["'`]mod\.open:([\w-]+)"#;
    IMPORTS = r#"(?:from|import)\s*\(?\s*["']\.\./([A-Za-z0-9_-]+)/"#;
    PICTURES = r#"["'`]mods/([A-Za-z0-9_-]+)/"#;
    CONSTANT = r"\bmod\s*:\s*([A-Z][A-Z0-9_]{1,30})\b";
    OUTSIDE = r#"\b(?:exec|hc|fetch|writeTextFile|WebSocket|playSound)\s*\(|from\s*["'](?:node:)?(?:net|child_process|http|https|dgram|fs|fs/promises)["']"#;
}

/// A mod folder somewhere in the gallery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// `owner/repository`, in small letters.
    pub repository: String,
    pub path: String,
    pub stars: u32,
}

/// The mod folders of the whole gallery by their name.
#[derive(Clone, Debug, Default)]
pub struct Index(pub BTreeMap<String, Vec<Known>>);

impl Index {
    /// `{name: [[repository, path, stars, ...], ...]}`
    pub fn from_json(value: &Value) -> Self {
        let known = |row: &Value| {
            Some(Known {
                repository: row.get(0)?.as_str()?.to_owned(),
                path: row.get(1)?.as_str()?.to_owned(),
                stars: row
                    .get(2)
                    .and_then(Value::as_u64)
                    .and_then(|stars| stars.try_into().ok())
                    .unwrap_or_default(),
            })
        };
        let names = value.as_object().into_iter().flatten();
        let names = names.map(|(name, rows)| {
            let rows = rows.as_array().into_iter().flatten();
            (name.clone(), rows.filter_map(known).collect())
        });
        Self(names.collect())
    }

    /// One repository a line, `owner/repository stars`, and below it its mod
    /// folders, each after a tab. The last part of a path is the mod's name.
    pub fn from_text(text: &str) -> Self {
        let mut index = Self::default();
        let mut repository = ("", 0);
        for line in text.lines() {
            match line.strip_prefix('\t') {
                Some(path) => index.add(repository.0, path, repository.1),
                None => {
                    let (name, stars) = line.split_once(' ').unwrap_or((line, ""));
                    repository = (name, stars.parse().unwrap_or_default());
                }
            }
        }
        index
    }

    /// Every mod folder of the gallery on 2026-12-24, by looking into all of its
    /// repositories. The gallery's own index tells less: names without paths.
    pub fn known() -> Self {
        Self::from_text(include_str!("../../data/mods.txt"))
    }

    pub fn add(&mut self, repository: &str, path: &str, stars: u32) {
        let name = path.rsplit('/').next().unwrap_or_default();
        let known = Known {
            repository: repository.to_owned(),
            path: path.to_owned(),
            stars,
        };
        self.0.entry(name.to_owned()).or_default().push(known);
    }

    /// Whether anything of the repository is known.
    pub fn has(&self, repository: &str) -> bool {
        self.0
            .values()
            .flatten()
            .any(|known| known.repository == repository)
    }

    fn get(&self, name: &str) -> &[Known] {
        self.0.get(name).map_or(&[], Vec::as_slice)
    }
}

/// The repositories on this computer.
pub trait Shelf {
    /// The files of `owner/repository`, if they are here.
    fn find(&self, repository: &str) -> Option<PathBuf>;
}

/// The mods this code opens or embeds, and the folders it imports from or takes
/// pictures from.
pub fn named_in(script: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let all = |pattern: &Pattern| -> Vec<String> {
        let found = pattern.all(script);
        found.iter().map(|one| one.text(1).to_owned()).collect()
    };
    let mut opens = BTreeSet::new();
    for pattern in [&*SHOWS, &*OPENS, &*KEY] {
        opens.extend(all(pattern));
    }
    let mut beside = BTreeSet::new();
    for pattern in [&*IMPORTS, &*PICTURES] {
        beside.extend(all(pattern));
    }
    // const MENU = "x-menu"; ... mod: MENU
    let constants: BTreeSet<String> = all(&CONSTANT).into_iter().collect();
    for constant in constants {
        opens.extend(all(&Pattern::new(format!(
            r#"\b{constant}\s*=\s*["'`]([\w-]+)["'`]"#
        ))));
    }
    let beside = beside
        .into_iter()
        .filter(|name| !opens.contains(name))
        .collect();
    (opens, beside)
}

/// Another repository of the same owner: the most starred, then by name.
fn by_owner(draft: &Draft<'_>, name: &str) -> Option<Known> {
    let me = draft.entry.repository;
    let owner = owner_of(me);
    let known = draft.planner.index.get(name).iter().filter(|known| {
        known.repository.split('/').next() == Some(owner)
            && known.repository.replace('/', "__") != me
            && !is_fixture(&known.path)
    });
    known
        .min_by_key(|known| (Reverse(known.stars), &known.repository, &known.path))
        .cloned()
}

/// The owner in `owner__repository`.
pub fn owner_of(repository: &str) -> &str {
    repository.split("__").next().unwrap_or_default()
}

fn is_credited(docs: &str, repository: &str) -> bool {
    let name = literal(repository);
    Pattern::any_case(&format!(r"(?<![\w-]){name}(?![\w-])")).is_in(docs)
}

/// One repository for each missing name, or the reason there is none.
type Chosen = (Vec<Foreign>, BTreeMap<String, String>);

fn by_gallery(draft: &Draft<'_>, names: &[String]) -> Chosen {
    let me = owner_of(draft.entry.repository);
    let candidates: Vec<(&String, Vec<&Known>)> = names
        .iter()
        .map(|name| {
            let known = draft.planner.index.get(name).iter().filter(|known| {
                known.repository.split('/').next() != Some(me) && !is_fixture(&known.path)
            });
            (name, known.collect())
        })
        .collect();
    let mut share: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, known) in &candidates {
        let repositories: BTreeSet<&str> = known
            .iter()
            .map(|known| known.repository.as_str())
            .collect();
        for repository in repositories {
            *share.entry(repository).or_default() += 1;
        }
    }
    let (mut chosen, mut lost) = (Vec::new(), BTreeMap::new());
    for (name, known) in candidates {
        if known.is_empty() {
            lost.insert(name.clone(), "not in the gallery".to_owned());
            continue;
        }
        match choose(&draft.docs, &known, &share) {
            Ok((repository, why)) => {
                let paths = known
                    .iter()
                    .filter(|known| known.repository == repository)
                    .map(|known| known.path.as_str());
                let path = paths.min_by_key(|path| (path.chars().count(), *path));
                chosen.push(Foreign {
                    name: name.clone(),
                    repository: repository.to_owned(),
                    path: path.unwrap_or_default().to_owned(),
                    why,
                });
            }
            Err(why) => {
                lost.insert(name.clone(), why);
            }
        }
    }
    (chosen, lost)
}

fn choose<'k>(
    docs: &str,
    known: &[&'k Known],
    share: &BTreeMap<&str, usize>,
) -> Result<(&'k str, String), String> {
    let repositories: BTreeSet<&str> = known
        .iter()
        .map(|known| known.repository.as_str())
        .collect();
    let owners: BTreeSet<Option<&str>> = repositories
        .iter()
        .map(|repository| repository.split('/').next())
        .collect();
    let mut credited = repositories
        .iter()
        .filter(|repository| is_credited(docs, repository));
    if let (Some(only), None) = (credited.next(), credited.next()) {
        return Ok((only, CREDITED.to_owned()));
    }
    let mut most: Vec<(usize, &str)> = repositories
        .iter()
        .map(|repository| {
            (
                share.get(repository).copied().unwrap_or_default(),
                *repository,
            )
        })
        .collect();
    most.sort_by(|one, other| other.cmp(one));
    let first = most.first().copied().unwrap_or_default();
    let second = most.get(1).map_or(0, |(count, _)| *count);
    if first.0 >= 3 && second < first.0 {
        return Ok((first.1, format!("has {} of the missing mods", first.0)));
    }
    if owners.len() == 1 {
        let best = known
            .iter()
            .min_by_key(|known| (Reverse(known.stars), &known.repository));
        if let Some(best) = best {
            return Ok((&best.repository, ALONE.to_owned()));
        }
    }
    if first.0 == 2 && second < 2 {
        return Ok((first.1, "has 2 of the missing mods".to_owned()));
    }
    let listed: Vec<&str> = repositories.into_iter().take(4).collect();
    Err(format!(
        "{} owners have one: {}",
        owners.len(),
        listed.join(", ")
    ))
}

/// Whether the code reads every prop the layouts hand it.
fn fits(script: &str, props: &BTreeSet<String>) -> bool {
    props
        .iter()
        .all(|prop| Pattern::new(format!(r"\b{}\b", literal(prop))).is_in(script))
}

fn props_in(draft: &Draft<'_>, name: &str) -> BTreeSet<String> {
    fn go(value: &Value, name: &str, out: &mut BTreeSet<String>) {
        match value {
            Value::Object(dict) => {
                if dict.get("mod").and_then(Value::as_str) == Some(name)
                    && let Some(Value::Object(props)) = dict.get("props")
                {
                    out.extend(props.keys().cloned());
                }
                dict.values().for_each(|value| go(value, name, out));
            }
            Value::Array(values) => values.iter().for_each(|value| go(value, name, out)),
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    for layout in draft.plan.layouts.values() {
        go(layout, name, &mut out);
    }
    out
}

/// Adds what the entry needs to the plan, and what those mods need, step by
/// step. `beside` are names that count only when the repository has them.
/// `may_guess` says whether the whole gallery may be asked for `wanted`.
/// Returns why something is still missing.
pub(super) fn gather(
    draft: &mut Draft<'_>,
    wanted: BTreeSet<String>,
    beside: BTreeSet<String>,
    mut may_guess: bool,
) -> Result<BTreeMap<String, String>> {
    let mut lost = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut asked: BTreeSet<String> = BTreeSet::new();
    let mut soft: BTreeSet<String> = beside.difference(&wanted).cloned().collect();
    let mut todo: BTreeSet<String> = wanted.union(&beside).cloned().collect();
    while !todo.is_empty() {
        let mut far = Vec::new();
        for name in std::mem::take(&mut todo) {
            let is_there = draft.plan.mods.contains_key(&name) || draft.is_shipped(&name);
            if is_there || name.starts_with("frame-") || !seen.insert(name.clone()) {
                continue;
            }
            let (root, base) = (draft.entry.root, &draft.plan.base);
            if let Some(folder) = draft.reader.in_repository(root, base, &name) {
                draft.take(&name, &folder, Taken::SAME_REPOSITORY)?;
            } else if soft.contains(&name) {
                continue;
            } else if let Some(known) = by_owner(draft, &name) {
                let foreign = Foreign {
                    name,
                    repository: known.repository,
                    path: known.path,
                    why: "same owner".to_owned(),
                };
                add(draft, foreign, &mut lost)?;
            } else {
                far.push(name);
            }
        }
        let (chosen, left_out) = by_gallery(draft, &far);
        lost.extend(left_out);
        for foreign in chosen {
            borrow(draft, foreign, may_guess, &mut lost)?;
        }
        let new: Vec<String> = draft
            .plan
            .mods
            .iter()
            .filter(|(name, folder)| folder.needed.is_some() && !asked.contains(*name))
            .map(|(name, _)| name.clone())
            .collect();
        let mut hard = BTreeSet::new();
        soft.clear();
        for name in &new {
            let (opens, uses) = named_in(draft.script(name));
            hard.extend(opens);
            soft.extend(uses);
        }
        asked.extend(new);
        soft.retain(|name| !hard.contains(name));
        if draft.plan.mods.len() < MOST_MODS {
            todo = hard.union(&soft).cloned().collect();
            todo.retain(|name| !seen.contains(name));
        }
        // What a borrowed mod itself opens is never guessed.
        may_guess = false;
    }
    Ok(lost)
}

/// Takes a mod of the whole gallery, if the rules let it.
fn borrow(
    draft: &mut Draft<'_>,
    foreign: Foreign,
    may_guess: bool,
    lost: &mut BTreeMap<String, String>,
) -> Result<()> {
    let Foreign {
        name,
        repository,
        path,
        why,
    } = &foreign;
    let is_credited = why == CREDITED;
    if !may_guess && !is_credited {
        lost.insert(name.clone(), format!("{repository} has one ({why})"));
        return Ok(());
    }
    let folder = draft
        .planner
        .shelf
        .find(repository)
        .map(|root| (root.join(path), root))
        .filter(|(folder, _)| folder.is_dir());
    if let Some((folder, root)) = folder {
        let script = draft.look(&folder, &root)?;
        if !fits(&script, &props_in(draft, name)) {
            let why = format!(
                "{repository} has one, but it does not read the props this layout gives it"
            );
            lost.insert(name.clone(), why);
            return Ok(());
        }
        if (why == ALONE || why.starts_with("has 2 ")) && OUTSIDE.is_in(&script) {
            let why = format!(
                "{repository} has one ({why}), but it reaches outside the window, too much for a guess"
            );
            lost.insert(name.clone(), why);
            return Ok(());
        }
    }
    if !is_credited {
        let note = format!(
            "{name} comes from {repository}: a guess by name ({why}), another author's code"
        );
        draft.plan.notes.push(note);
        draft.plan.guesses.push(foreign.clone());
    }
    add(draft, foreign, lost)
}

fn add(draft: &mut Draft<'_>, foreign: Foreign, lost: &mut BTreeMap<String, String>) -> Result<()> {
    let root = draft.planner.shelf.find(&foreign.repository);
    let folder = root.as_deref().map(|root| root.join(&foreign.path));
    let (Some(root), Some(folder)) = (root, folder.filter(|folder| folder.is_dir())) else {
        let why = format!(
            "it is in {}, which is not on this computer",
            foreign.repository
        );
        lost.insert(foreign.name.clone(), why);
        draft.plan.fetch.push(foreign);
        return Ok(());
    };
    let from = Taken {
        needed: Some(&foreign.why),
        repository: Some(&foreign.repository),
        root: Some(&root),
    };
    draft.take(&foreign.name, &folder, from)
}
