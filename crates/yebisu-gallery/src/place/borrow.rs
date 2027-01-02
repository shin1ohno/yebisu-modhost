//! Files that a mod imports but its folder lacks, because the author's install
//! step puts them there.
//!
//! Each one is looked for and never made by running that step. In this order:
//! the same file in another copy of the same mod in the repository (a build or
//! release folder); a file of the repository that several mods share, when there
//! is one or all copies are equal; a `cp` line in the documents that makes it from
//! a file the mod has; a line in the documents or the code that says it is a copy
//! of one of Herdr's own mods. What several different files could be is left alone
//! and told.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use super::{
    files::{below, hash_file, walk},
    patches::from_file,
    text::{self, Pattern, length, literal, patterns},
};

patterns! {
    SHARED = r"(^|/)(_?shared|common|libs?|kit|core|src|vendor)(/|$)";
    STATIC = r#"(?:^|[;\n}])\s*(?:import|export)\b[^'"`;()]*?["'](\.{1,2}/[^"'#?]+)["']"#;
    BLOCK_COMMENT = r"(?s)/\*.*?\*/";
    LINE_COMMENT = r"(?m)^\s*(//|\*).*$";
    IN_MODS = r"(^|/)mods/";
    BASE_COPY = r"\A(?:([\w-]+)-base(?:/([\w./-]+)|\.m?js))\z";
    COPY_LINE = r"(?m)^[\s$>]*cp\s+(?:-\w+\s+)*(\S+)\s+(\S+)";
    SAYS_COPY = r"(?i)cop(?:y|ie)|shipped|installed";
}

const SKIPPED: [&str; 8] = [
    ".git",
    "node_modules",
    "__pycache__",
    "test",
    "tests",
    "__tests__",
    "fixtures",
    "target",
];
/// One name, many files: their folder must agree too.
const GENERIC: [&str; 7] = [
    "index.js",
    "main.js",
    "config.js",
    "settings.js",
    "data.js",
    "utils.js",
    "util.js",
];
const ROUNDS: usize = 12;
const NOWHERE: &str = "not in the repository";

/// A file of a mod that is going to be installed.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    Text(String),
}

impl Source {
    fn read(&self) -> String {
        match self {
            Self::File(path) => text::read(path).unwrap_or_default(),
            Self::Text(text) => text.clone(),
        }
    }
}

impl Source {
    /// Of its bytes.
    pub fn hash(&self) -> crate::Result<[u8; 32]> {
        let mut hash = Sha256::new();
        match self {
            Self::File(path) => hash_file(path, &mut hash)?,
            Self::Text(text) => hash.update(text),
        }
        Ok(hash.finalize().into())
    }
}

/// The files of a mod by their path in it, as they would be installed.
pub type Files = BTreeMap<String, Source>;

/// Where to look.
pub struct Ask<'a> {
    pub name: &'a str,
    /// The mod's folder in the repository `root`.
    pub folder: &'a Path,
    pub root: &'a Path,
    /// The entry's folder.
    pub base: &'a Path,
    pub docs: &'a str,
    /// The folder with Herdr's mods.
    pub shipped: &'a Path,
}

/// What an entry's mod lacked.
#[derive(Debug, Default, PartialEq)]
pub struct Completed {
    /// The files that were found, and where, for the person.
    pub added: Vec<(String, PathBuf, String)>,
    /// Files beside the mod's own folder, by their path from `mods`.
    pub beside: BTreeMap<String, PathBuf>,
    /// What is nowhere, and why.
    pub missing: BTreeMap<String, String>,
}

fn is_script(path: &str) -> bool {
    (path.ends_with(".js") || path.ends_with(".mjs")) && !path.contains(".test.")
}

fn is_skipped(path: &str) -> bool {
    let mut folders = path.split('/').rev().skip(1);
    folders.any(|folder| SKIPPED.contains(&folder))
}

fn imports(script: &str) -> Vec<String> {
    let bare = BLOCK_COMMENT.replace(script, |_| String::new());
    let bare = LINE_COMMENT.replace(&bare, |_| String::new());
    let all = STATIC.all(&bare);
    all.iter().map(|one| one.text(1).to_owned()).collect()
}

/// The files of a mod that a script imports, by the script.
type Wanted = BTreeMap<String, Vec<String>>;

fn wanted(files: &Files, known: &mut Wanted) {
    for (file, source) in files {
        if is_script(file) && !is_skipped(file) && !known.contains_key(file) {
            let all = imports(&source.read()).into_iter();
            let all = all.map(|import| from_file(file, &import)).collect();
            known.insert(file.clone(), all);
        }
    }
}

/// Each script with a file it imports that is not there.
fn lost(files: &Files, wanted: &Wanted) -> BTreeSet<(String, String)> {
    let folders: BTreeSet<&str> = files
        .keys()
        .flat_map(|file| file.match_indices('/').map(|(at, _)| &file[..at]))
        .collect();
    let has = |path: &str| files.contains_key(path) || folders.contains(path);
    let pairs = wanted
        .iter()
        .flat_map(|(file, all)| all.iter().map(move |want| (file, want)));
    // `..` leads to what will stand beside it in the app's folder `mods`.
    pairs
        .filter(|(_, want)| !has(want.as_str()))
        .map(|(file, want)| (file.clone(), want.clone()))
        .collect()
}

/// The way from the folder of a file to another one, both seen from one place.
fn way(file: &str, to: &str) -> String {
    let folder: Vec<&str> = file.split('/').rev().skip(1).collect();
    let folder: Vec<&str> = folder.into_iter().rev().collect();
    let to: Vec<&str> = to.split('/').collect();
    let shared = folder.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..", folder.len() - shared);
    let down = to.iter().skip(shared).copied();
    up.chain(down).collect::<Vec<_>>().join("/")
}

fn scripts_of(folder: &Path) -> Vec<PathBuf> {
    let keep = |_: &Path, name: &str| !SKIPPED.contains(&name);
    let all = walk(folder, &keep).into_iter().flat_map(|part| {
        let path = part.path;
        let scripts = part.files.into_iter().filter(|file| is_script(file));
        scripts.map(move |file| path.join(file))
    });
    all.collect()
}

/// The scripts and JSON files of a repository by their name.
fn by_name(root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let keep = |_: &Path, name: &str| !SKIPPED.contains(&name);
    for part in walk(root, &keep) {
        for file in part.files {
            if [".js", ".mjs", ".json"]
                .iter()
                .any(|end| file.ends_with(end))
            {
                let path = below(&part.path.join(&file), root);
                out.entry(file).or_default().push(path);
            }
        }
    }
    out
}

/// How many parts two paths share at their end.
fn same_end(one: &str, other: &str) -> usize {
    let pairs = one.rsplit('/').zip(other.rsplit('/'));
    pairs.take_while(|(a, b)| a == b).count()
}

fn digest(path: &Path) -> Option<[u8; 32]> {
    if text::is_over() {
        return None;
    }
    let mut hash = Sha256::new();
    hash_file(path, &mut hash).ok()?;
    Some(hash.finalize().into())
}

fn near(paths: &[&String], base: &str) -> Option<String> {
    let rank = |path: &str| {
        let shared = path.split('/').zip(base.split('/'));
        let shared: Vec<&str> = shared
            .take_while(|(a, b)| a == b)
            .map(|(part, _)| part)
            .collect();
        let depth = std::cmp::Reverse(path.matches('/').count());
        (length(&shared.join("/")), depth, path.to_owned())
    };
    let best = paths.iter().max_by_key(|path| rank(path))?;
    Some((*best).clone())
}

/// A file of the repository, or why there is none.
fn find(
    want: &str,
    ask: &Ask<'_>,
    all: &BTreeMap<String, Vec<String>>,
) -> Result<String, &'static str> {
    let Ask { name, root, .. } = *ask;
    let base = below(ask.base, root);
    let file = want.rsplit('/').next().unwrap_or_default();
    let paths = all.get(file).into_iter().flatten();
    let paths: Vec<&String> = paths.filter(|path| root.join(path).is_file()).collect();
    if paths.is_empty() {
        return Err(NOWHERE);
    }
    let whole = format!("{name}/{want}");
    let own: Vec<&String> = paths
        .iter()
        .filter(|path| ***path == whole || path.ends_with(&format!("/{whole}")))
        .copied()
        .collect();
    if !own.is_empty() {
        return near(&own, &base).ok_or(NOWHERE);
    }
    let best = paths.iter().map(|path| same_end(want, path)).max();
    let best = best.unwrap_or_default();
    let mut some = paths;
    some.retain(|path| same_end(want, path) == best);
    let hash = |path: &String| digest(&root.join(path));
    let is_shared = |path: &String| {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        SHARED.is_in(folder) && !IN_MODS.is_in(path)
    };
    if GENERIC.contains(&file) && best < 2 {
        // Shared only if another mod holds the same copy of it.
        let others: BTreeSet<_> = some
            .iter()
            .filter(|path| IN_MODS.is_in(path))
            .map(|path| hash(path))
            .collect();
        some.retain(|path| is_shared(path) && others.contains(&hash(path)));
        if some.is_empty() {
            return Err(NOWHERE);
        }
    }
    let kinds = |paths: &[&String]| -> usize {
        let hashes: BTreeSet<_> = paths.iter().map(|path| hash(path)).collect();
        hashes.len()
    };
    if kinds(&some) > 1 {
        some.retain(|path| is_shared(path));
        if kinds(&some) != 1 {
            return Err("several different files have this name");
        }
    }
    near(&some, &base).ok_or(NOWHERE)
}

/// What the documents or the comments say a file is a copy of.
enum Told {
    /// A file of the mod itself.
    Own(String),
    /// A file of one of Herdr's mods.
    Herdrs(String),
}

fn told(want: &str, name: &str, text: &str, shipped: &BTreeSet<String>) -> Option<Told> {
    let file = want.rsplit('/').next().unwrap_or_default();
    if let Some(groups) = BASE_COPY.groups(want)
        && shipped.contains(groups.text(1))
    {
        let inside = groups.get(2).unwrap_or("main.js");
        return Some(Told::Herdrs(format!("{}/{inside}", groups.text(1))));
    }
    let bare = |word: &str| word.trim_matches(['`', '"', '\'']).to_owned();
    let of_mod = Pattern::new(format!(r"/{}/([\w./-]+)$", literal(name)));
    for groups in COPY_LINE.all(text) {
        let (from, to) = (bare(groups.text(1)), bare(groups.text(2)));
        if to.ends_with(&format!("/{file}"))
            && let Some(own) = of_mod.groups(&from)
        {
            return Some(Told::Own(own.text(1).to_owned()));
        }
    }
    let quoted = literal(file);
    let any: Vec<String> = shipped.iter().map(|name| literal(name)).collect();
    let any = if any.is_empty() {
        "$.".to_owned()
    } else {
        any.join("|")
    };
    let of_shipped = Pattern::new(format!(r"(?<![\w-])({any})/([\w.-]+\.m?js)\b"));
    for groups in Pattern::new(format!(r"[^\n]*{quoted}[^\n]*(?:\n[^\n]*)?")).all(text) {
        let said = groups.text(0);
        for hit in of_shipped.all(said) {
            if hit.text(2) != file && SAYS_COPY.is_in(said) {
                let path = format!("{}/{}", hit.text(1), hit.text(2));
                return Some(Told::Herdrs(path));
            }
        }
    }
    let copies = Pattern::new(format!(r"[^\n]*\b[Cc]opy[^\n]*?`([\w-]+)`[^\n]*{quoted}"));
    let copies = copies.all(text);
    let mut names = copies.iter().map(|groups| groups.text(1));
    let name = names.find(|name| shipped.contains(*name))?;
    Some(Told::Herdrs(format!("{name}/main.js")))
}

fn is_below(path: &Path, top: &Path) -> bool {
    let (Ok(path), Ok(top)) = (fs::canonicalize(path), fs::canonicalize(top)) else {
        return false;
    };
    path != top && path.starts_with(&top)
}

/// Finds what the mod's scripts import and nobody brings.
pub fn complete(ask: &Ask<'_>, mut files: Files) -> Completed {
    let mut out = Completed::default();
    let mut tried: BTreeSet<String> = BTreeSet::new();
    let mut came: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut all = None;
    let mut comments = None;
    let shipped: BTreeSet<String> = super::files::names(ask.shipped).into_iter().collect();
    let mut known = Wanted::new();
    for _ in 0..ROUNDS {
        wanted(&files, &mut known);
        let mut todo = lost(&files, &known);
        todo.retain(|(_, want)| !tried.contains(want));
        if todo.is_empty() {
            break;
        }
        for (file, want) in todo {
            if text::is_over() || !tried.insert(want.clone()) {
                continue;
            }
            if let Some(path) = want.strip_prefix("../") {
                // Beside the mod folders: only the very file next to the original.
                let at = ask.folder.parent().unwrap_or(ask.root).join(path);
                let is_beside = !path.starts_with("../") && at.is_file();
                if is_beside && is_below(&at, ask.root) {
                    out.beside.insert(path.to_owned(), at);
                } else {
                    out.missing.insert(want, "outside the mod".to_owned());
                }
                continue;
            }
            // The file next to the one that was taken.
            let beside = came.get(&file).and_then(|from| {
                let path = from.parent()?.join(way(&file, &want));
                path.is_file().then_some(path)
            });
            let found = match beside {
                Some(path) => Ok((path.clone(), below(&path, ask.root))),
                None => {
                    let all = all.get_or_insert_with(|| by_name(ask.root));
                    find(&want, ask, all).map(|path| (ask.root.join(&path), path))
                }
            };
            let (why, mut found) = match found {
                Ok(found) => (NOWHERE, Some(found)),
                Err(why) => (why, None),
            };
            if found.is_none() {
                let text = comments.get_or_insert_with(|| {
                    let scripts = scripts_of(ask.folder).into_iter();
                    let scripts = scripts.filter_map(|path| text::read(&path));
                    let all: Vec<String> =
                        [ask.docs.to_owned()].into_iter().chain(scripts).collect();
                    all.join("\n")
                });
                found = match told(&want, ask.name, text, &shipped) {
                    Some(Told::Own(path)) => match files.get(&path) {
                        Some(Source::File(own)) => Some((own.clone(), path)),
                        _ => None,
                    },
                    Some(Told::Herdrs(path)) => {
                        Some((ask.shipped.join(&path), format!("Herdr's {path}")))
                    }
                    None => None,
                };
            }
            let is_safe = |path: &Path| is_below(path, ask.root) || is_below(path, ask.shipped);
            match found.filter(|(path, _)| path.is_file() && is_safe(path)) {
                Some((path, place)) => {
                    files.insert(want.clone(), Source::File(path.clone()));
                    came.insert(want.clone(), path.clone());
                    out.added.push((want, path, place));
                }
                None => {
                    out.missing.insert(want, why.to_owned());
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "borrow_tests.rs"]
mod tests;
