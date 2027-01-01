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
//!    program, opens no connection and writes no file, or
//! 4. it is the most starred of several whose code reads every value this entry
//!    hands to a mod of that name: the two were written for each other. The others
//!    are listed as choices.
//!
//! 2 and 3 go by name alone, 4 by name and protocol; all are recorded as guesses,
//! because they add another author's code. Otherwise nothing is installed and the
//! candidates are listed. Every candidate must read the props the layout gives it.
//!
//! Before the gallery comes a repository that the entry's own files name as the
//! home of its parts ([`companions`](super::companions)).

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use serde_json::Value;

use super::{
    companions::Companions,
    docs::flow,
    draft::{Draft, Taken},
    files::is_fixture,
    plan::{Choice, Foreign},
    text::{Pattern, length, literal, patterns, strip},
};
use crate::Result;

/// The mods of one plan.
const MOST_MODS: usize = 60;

const CREDITED: &str = "credited";
const ALONE: &str = "the only owner with this name";
const PROTOCOL: &str = "the most used of those that read what this one sends it";
/// Candidates for one name whose code is fetched to see whether they fit.
const MOST_CANDIDATES: usize = 4;

/// Names of programs, which a document asks for like a mod.
const PROGRAMS: [&str; 20] = [
    "git", "code", "gh", "node", "npm", "python", "python3", "jq", "vim", "nvim", "tmux", "fzf",
    "rg", "ssh", "docker", "claude", "codex", "pi", "opencode", "gemini",
];

patterns! {
    SHOWS = r#"\bmod["']?\s*:\s*["'`]([A-Za-z0-9_-]+)["'`]"#;
    OPENS = r#"mod\.open["'`]\s*,\s*\{\s*["']?name["']?\s*:\s*["'`]([\w-]+)["'`]"#;
    KEY = r#"["'`]mod\.open:([\w-]+)"#;
    IMPORTS = r#"(?:from|import)\s*\(?\s*["']\.\./([A-Za-z0-9_-]+)/"#;
    PICTURES = r#"["'`]mods/([A-Za-z0-9_-]+)/"#;
    COMMENT_LINE = r"(?m)^\s*(//|\*).*$";
    INSIDE = r#"(?:\}|\+\s*["'`]|[\w.])/mods/([A-Za-z0-9_-]+)/[\w./-]*[\w-]\.\w+"#;
    ASKS = r"(?i)(?:^|[.:;*(|-]\s*|\*\*)(?:it |also |this mod |the mod )?(?:needs|requires?|depends on|mods? it needs|install [^.]{0,40}first)\b|must (?:also )?be installed|have to be installed|also install\b|(?:必须|需要)(?:先)?安装|が必要";
    SPARE = r"(?i)no longer|\bnot need|n't need|isn't needed|not required|\boptional|works? without|no dependenc|if installed|when installed|\bonly for\b|when you want";
    SENTENCES = r"\n|(?<=[.!?])\s+(?=[A-Z`*])";
    SETS = r#"\b([A-Z][A-Z0-9_]*)\s*=\s*["'`]([\w.:-]+)["'`]"#;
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

    /// The commit they are of.
    fn commit(&self, repository: &str) -> Option<String>;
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
    // A program or file inside a sibling: `${appHome()}/mods/x-chat/model/routes.py`
    let bare = COMMENT_LINE.replace(script, |_| String::new());
    let inside = INSIDE.all(&bare).into_iter();
    beside.extend(inside.map(|one| one.text(1).to_owned()));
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

/// Mods of the same repository that the documents say must be installed too.
pub fn asked(docs: &str, names: &BTreeSet<String>) -> BTreeSet<String> {
    let names = names
        .iter()
        .filter(|name| !PROGRAMS.contains(&name.as_str()));
    let names: Vec<(&String, Pattern)> = names
        .map(|name| {
            let quoted = format!(r"(?:`|\[|\*\*|/){}(?:`|\]|\*\*|/)", literal(name));
            (name, Pattern::new(quoted))
        })
        .collect();
    let mut out = BTreeSet::new();
    for sentence in SENTENCES.split(docs) {
        if length(sentence) > 600 || !ASKS.is_in(strip(sentence)) || SPARE.is_in(sentence) {
            continue;
        }
        let named = names.iter().filter(|(_, quoted)| quoted.is_in(sentence));
        out.extend(named.map(|(name, _)| (*name).clone()));
    }
    out
}

/// The shared values this code writes for a mod of that name:
/// `setShared("<name>.open", …)`.
fn handed(script: &str, name: &str, out: &mut BTreeSet<String>) {
    let quoted = literal(name);
    let direct = Pattern::new(format!(r#"setShared\(\s*["'`]({quoted}\.[\w.:-]+)["'`]"#));
    out.extend(direct.all(script).iter().map(|one| one.text(1).to_owned()));
    let start = format!("{name}.");
    for one in SETS.all(script) {
        let (constant, key) = (one.text(1), one.text(2));
        let is_key = key.len() > start.len() && key.starts_with(&start);
        if is_key && Pattern::new(format!(r"setShared\(\s*{constant}\b")).is_in(script) {
            out.insert(key.to_owned());
        }
    }
}

/// Whether a mod reads all these values.
fn speaks(script: &str, keys: &BTreeSet<String>) -> bool {
    !keys.is_empty()
        && script.contains("shared(")
        && keys
            .iter()
            .all(|key| Pattern::new(format!(r#"["'`]{}["'`]"#, literal(key))).is_in(script))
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
                    ..Foreign::default()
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

/// What is known while names are looked for.
struct Search {
    /// Why something is still missing.
    lost: BTreeMap<String, String>,
    /// Names that count only when the repository has them: folders that are only
    /// read from.
    soft: BTreeSet<String>,
    /// Which borrowed mods ask for a name.
    of: BTreeMap<String, BTreeSet<String>>,
    /// The documents with a paragraph on each line.
    flow: String,
    companions: Option<Companions>,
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
    let mut search = Search {
        lost: BTreeMap::new(),
        soft: beside.difference(&wanted).cloned().collect(),
        of: BTreeMap::new(),
        flow: flow(&draft.docs),
        companions: None,
    };
    let mut seen = BTreeSet::new();
    let mut asked: BTreeSet<String> = BTreeSet::new();
    let mut todo: BTreeSet<String> = wanted.union(&beside).cloned().collect();
    while !todo.is_empty() {
        let mut far = Vec::new();
        for name in std::mem::take(&mut todo) {
            let is_there = draft.plan.mods.contains_key(&name) || draft.is_shipped(&name);
            if is_there || name.starts_with("frame-") || !seen.insert(name.clone()) {
                continue;
            }
            if !look_near(draft, &name, &mut search)? {
                far.push(name);
            }
        }
        look_far(draft, &far, may_guess, &mut search)?;
        let new: Vec<String> = draft
            .plan
            .mods
            .iter()
            .filter(|(name, folder)| folder.needed.is_some() && !asked.contains(*name))
            .map(|(name, _)| name.clone())
            .collect();
        let mut hard = BTreeSet::new();
        search.soft.clear();
        for name in &new {
            let (opens, uses) = named_in(draft.script(name));
            let Some(folder) = draft.plan.mods.get(name) else {
                continue;
            };
            if folder.repository.is_some() {
                // What a part opens in turn is another feature, not a part.
                let why = folder.needed.as_deref().unwrap_or_default();
                let is_part = folder.is_files_only || why.starts_with("with ");
                let opens = opens.iter().filter(|_| !is_part);
                for other in uses.iter().chain(opens) {
                    let of = search.of.entry(other.clone()).or_default();
                    of.insert(name.clone());
                }
            }
            if !folder.is_files_only {
                hard.extend(opens);
            }
            search.soft.extend(uses);
        }
        asked.extend(new);
        search.soft.retain(|name| !hard.contains(name));
        if draft.plan.mods.len() < MOST_MODS {
            todo = hard.union(&search.soft).cloned().collect();
            todo.retain(|name| !seen.contains(name));
        }
        // What a borrowed mod itself opens is never guessed.
        may_guess = false;
    }
    Ok(search.lost)
}

/// Looks for a name in the same repository, in the one of the mod that asks for it,
/// at the same owner and where the entry's files say it lives. Whether the whole
/// gallery need not be asked.
fn look_near(draft: &mut Draft<'_>, name: &str, search: &mut Search) -> Result<bool> {
    let (root, base) = (draft.entry.root, draft.plan.base.clone());
    if let Some(folder) = draft.reader.in_repository(root, &base, name) {
        draft.take(name, &folder, Taken::SAME_REPOSITORY)?;
        return Ok(true);
    }
    // A borrowed mod's own sibling: no guess.
    for asker in search.of.get(name).into_iter().flatten() {
        let Some(by) = draft.plan.mods.get(asker).cloned() else {
            continue;
        };
        if let Some(folder) = draft.reader.in_repository(&by.root, &by.folder, name) {
            let from = Taken {
                needed: Some(&format!("with {asker}")),
                repository: by.repository.as_deref(),
                commit: by.commit.as_deref(),
                root: Some(&by.root),
            };
            draft.take(name, &folder, from)?;
            return Ok(true);
        }
    }
    let foreign = |known: Known, why: &str| Foreign {
        name: name.to_owned(),
        repository: known.repository,
        path: known.path,
        why: why.to_owned(),
        ..Foreign::default()
    };
    if search.soft.contains(name) {
        // A folder it only reads: from where the documents say, never guessed.
        let known = draft.planner.index.get(name).iter().filter(|known| {
            !is_fixture(&known.path)
                && known.repository.replace('/', "__") != draft.entry.repository
                && is_credited(&draft.docs, &known.repository)
        });
        let known =
            known.min_by_key(|known| (Reverse(known.stars), &known.repository, &known.path));
        let hit = match known.cloned() {
            Some(known) => Some(foreign(known, CREDITED)),
            None => by_owner(draft, name).map(|known| foreign(known, "same owner")),
        };
        if let Some(hit) = hit {
            add(draft, hit, &mut search.lost)?;
        }
        if let Some(folder) = draft.plan.mods.get_mut(name) {
            folder.is_files_only = true;
        }
        return Ok(true);
    }
    if let Some(known) = by_owner(draft, name) {
        add(draft, foreign(known, "same owner"), &mut search.lost)?;
        return Ok(true);
    }
    let companions = search
        .companions
        .get_or_insert_with(|| Companions::read(draft.entry, &base));
    for companion in companions.of(draft.entry, name, &search.flow) {
        let why = format!("named in {}", companion.file);
        let Some(here) = draft.planner.shelf.find(&companion.repository) else {
            if draft.planner.index.has(&companion.repository) {
                // It is known, and has no such mod.
                continue;
            }
            search.lost.entry(name.to_owned()).or_insert_with(|| {
                format!(
                    "it may be in {}, {why}, which is not on this computer",
                    companion.repository
                )
            });
            draft.plan.fetch.push(Foreign {
                name: name.to_owned(),
                repository: companion.repository,
                why,
                reference: companion.reference,
                is_companion: true,
                ..Foreign::default()
            });
            continue;
        };
        if let Some(folder) = draft.reader.in_repository(&here, &here, name) {
            let commit = draft.planner.shelf.commit(&companion.repository);
            let from = Taken {
                needed: Some(&why),
                repository: Some(&companion.repository),
                commit: commit.as_deref(),
                root: Some(&here),
            };
            draft.take(name, &folder, from)?;
            search.lost.remove(name);
            return Ok(true);
        }
    }
    Ok(false)
}

/// Asks the whole gallery.
fn look_far(
    draft: &mut Draft<'_>,
    names: &[String],
    may_guess: bool,
    search: &mut Search,
) -> Result<()> {
    let (chosen, mut left_out) = by_gallery(draft, names);
    let mut chosen = chosen;
    for name in names {
        let is_open = left_out
            .get(name)
            .is_some_and(|why| why.contains("owners have one"));
        if is_open && let Some(foreign) = by_protocol(draft, name)? {
            left_out.remove(name);
            search.lost.remove(name);
            chosen.push(foreign);
        }
    }
    for (name, why) in left_out {
        search.lost.entry(name).or_insert(why);
    }
    for foreign in chosen {
        borrow(draft, foreign, may_guess, &mut search.lost)?;
    }
    Ok(())
}

/// The most starred mod of this name that reads what the entry sends to it.
fn by_protocol(draft: &mut Draft<'_>, name: &str) -> Result<Option<Foreign>> {
    let mut keys = BTreeSet::new();
    for script in draft.scripts.values() {
        handed(script, name, &mut keys);
    }
    if keys.is_empty() {
        return Ok(None);
    }
    let mut known: Vec<Known> = draft.planner.index.get(name).to_vec();
    known.retain(|known| !is_fixture(&known.path));
    known.sort_by_key(|known| {
        (
            Reverse(known.stars),
            known.repository.clone(),
            known.path.clone(),
        )
    });
    let mut all: Vec<Foreign> = Vec::new();
    let mut count = 0;
    for known in known {
        let foreign = Foreign {
            name: name.to_owned(),
            repository: known.repository,
            path: known.path,
            why: PROTOCOL.to_owned(),
            ..Foreign::default()
        };
        let Some(root) = draft.planner.shelf.find(&foreign.repository) else {
            // To look whether it fits, its files have to be here.
            count += 1;
            if count <= MOST_CANDIDATES {
                draft.plan.fetch.push(foreign);
            }
            continue;
        };
        let folder = root.join(&foreign.path);
        if folder.is_dir() && speaks(&draft.look(&folder, &root)?, &keys) {
            all.push(foreign);
        }
    }
    let mut repositories: Vec<String> = Vec::new();
    for one in &all {
        if !repositories.contains(&one.repository) {
            repositories.push(one.repository.clone());
        }
    }
    let first = all.into_iter().next();
    if first.is_some() {
        draft.plan.choices.push(Choice {
            name: name.to_owned(),
            repositories,
        });
    }
    Ok(first)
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
        ..
    } = &foreign;
    let is_credited = why == CREDITED;
    if !may_guess && !is_credited && why != PROTOCOL {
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
        let note =
            format!("{name} comes from {repository}: a guess ({why}), another author's code");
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
    let commit = draft.planner.shelf.commit(&foreign.repository);
    let from = Taken {
        needed: Some(&foreign.why),
        repository: Some(&foreign.repository),
        commit: commit.as_deref(),
        root: Some(&root),
    };
    draft.take(&foreign.name, &folder, from)
}
