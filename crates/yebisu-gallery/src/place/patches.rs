//! Copies of Herdr's own mods that an entry changes with a patch file: "clone
//! `spaces`, then `patch -p1 < spaces.patch`".
//!
//! A patch counts when the documents name it, it lies among the entry's own files,
//! and every hunk of it fits one of the installed Herdr's mods, with at most two
//! lines of context left out, as patch(1) allows. Then the entry gets a copy of
//! that mod with the changes in, under the name the documents give it, and the
//! copy stands where Herdr's own one stands.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use indexmap::IndexMap;

use super::{
    files::{below, walk},
    text::{Pattern, head, is_over, literal, patterns},
};

patterns! {
    ASIDE = r"(^|/)(native|vendor|demo|samples?|fixtures?|tests?|evidence|maintenance|upstream|compat|node_modules|\.git)(/|$)";
    ELSEWHERE = r"(^|/)(node_modules|tests?|\.git)(/|$)";
    HUNK = r"\A@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@";
    DATED = r"\s+\d{4}-\d\d-\d\d .*$";
    IN_A_MOD = r"\A(?:.*/)?mods/([\w-]+)/(.+)$";
    IMPORT = r#"(?:^|[;\n}])\s*(?:import|export)\b[^'"`;()]*?["'](\.{1,2}/[^"'#?]+)["']"#;
    CLONE = r"mod\.clone\b[^\n`]{0,12}?(\{[^}\n]*\}|--[^\n`]*)";
    CLONE_NAME = r#"(?:"name"\s*:\s*"|--name[ =]|\bname\s*:\s*")([\w-]+)"#;
    CLONE_AS = r#"(?:"as"\s*:\s*"|--as[ =]|\bas\s*:\s*")([\w-]+)"#;
    NO_WORD = r"[^a-z0-9]+";
}

/// Patches of one entry that are looked at.
const MOST_PATCHES: usize = 12;

/// A copy of one of Herdr's mods with changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// What the copy is called.
    pub name: String,
    pub of: String,
    /// New texts by their path in the mod.
    pub files: BTreeMap<String, String>,
    /// What changes it, for the person.
    pub by: String,
}

/// What is left out, and why.
pub type LeftOut = Vec<(String, String)>;

struct Hunk {
    start: usize,
    /// Each with its sign: a space, `-` or `+`.
    lines: Vec<(char, String)>,
}

struct FilePatch {
    old: Option<String>,
    new: Option<String>,
    hunks: Vec<Hunk>,
}

impl FilePatch {
    fn name(&self) -> &str {
        self.new
            .as_deref()
            .or(self.old.as_deref())
            .unwrap_or_default()
    }
}

pub fn read(path: &Path) -> Option<String> {
    String::from_utf8(crate::disk::read_untrusted(path)?).ok()
}

/// The files of a unified diff; nothing when it is something else.
fn parse(text: &str) -> Option<Vec<FilePatch>> {
    let text = text.replace("\r\n", "\n");
    let rows: Vec<&str> = text.split('\n').collect();
    let name_of = |line: &str| {
        let name = line.get(4..)?.split('\t').next()?.trim();
        (name != "/dev/null").then(|| DATED.replace(name, |_| String::new()))
    };
    let mut files: Vec<FilePatch> = Vec::new();
    let mut at = 0;
    while let Some(row) = rows.get(at) {
        at += 1;
        let next = rows.get(at).filter(|next| next.starts_with("+++ "));
        if row.starts_with("--- ")
            && let Some(next) = next
        {
            files.push(FilePatch {
                old: name_of(row),
                new: name_of(next),
                hunks: Vec::new(),
            });
            at += 1;
        } else if let Some(groups) = HUNK.groups(row)
            && let Some(file) = files.last_mut()
        {
            let count = |group| {
                groups
                    .get(group)
                    .map_or(Some(1), |count| count.parse().ok())
            };
            let (mut old, mut new): (usize, usize) = (count(2)?, count(4)?);
            let mut lines = Vec::new();
            while old > 0 || new > 0 {
                let row = rows.get(at)?;
                at += 1;
                let sign = row.chars().next().unwrap_or(' ');
                match sign {
                    '\\' => continue,
                    ' ' => (old, new) = (old.checked_sub(1)?, new.checked_sub(1)?),
                    '-' => old = old.checked_sub(1)?,
                    '+' => new = new.checked_sub(1)?,
                    _ => return None,
                }
                let body = row.get(sign.len_utf8()..).unwrap_or_default();
                lines.push((sign, body.to_owned()));
            }
            let start = groups.text(1).parse().ok()?;
            file.hunks.push(Hunk { start, lines });
        } else if row.starts_with("GIT binary patch") || row.starts_with("Binary files") {
            return None;
        }
    }
    files.retain(|file| !file.hunks.is_empty());
    (!files.is_empty()).then_some(files)
}

/// The text with all hunks in. Also how far they had to move and how much context
/// was left out.
fn fit(text: &str, hunks: &[Hunk]) -> Option<(String, usize)> {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let text = text.replace("\r\n", "\n");
    let mut have: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let (mut shift, mut cost) = (0_i64, 0);
    for hunk in hunks {
        if is_over() {
            return None;
        }
        let lines = &hunk.lines;
        let is_change = |line: &(char, String)| line.0 != ' ';
        let before = lines.iter().position(is_change).unwrap_or_default();
        let after = lines.iter().rev().position(is_change).unwrap_or_default();
        let placed = (0..3).find_map(|fuzz| {
            let (first, last) = (before.min(fuzz), after.min(fuzz));
            if fuzz > 0 && first == 0 && last == 0 {
                return None;
            }
            let part = lines.get(first..lines.len() - last)?;
            let side = |sign: char| -> Vec<&String> {
                let lines = part.iter().filter(|line| line.0 == ' ' || line.0 == sign);
                lines.map(|line| &line.1).collect()
            };
            let (old, new) = (side('-'), side('+'));
            let want = i64::try_from(hunk.start + first).ok()? - 1 + shift;
            let at = if old.is_empty() {
                let at = usize::try_from((want + 1).max(0)).ok()?;
                if hunk.start == 0 {
                    0
                } else {
                    at.min(have.len())
                }
            } else {
                let is_here = |at: &usize| have[*at..].iter().zip(&old).all(|(a, b)| a == *b);
                let spots = 0..(have.len() + 1).saturating_sub(old.len());
                spots
                    .filter(is_here)
                    .min_by_key(|at| want.abs_diff(i64::try_from(*at).unwrap_or(i64::MAX)))?
            };
            let new: Vec<String> = new.into_iter().cloned().collect();
            Some((at, old.len(), new, want, fuzz))
        });
        let (at, old, new, want, fuzz) = placed?;
        let moved = i64::try_from(at).ok()? - want;
        cost += usize::try_from(moved.unsigned_abs()).ok()? + 200 * fuzz;
        shift += i64::try_from(new.len()).ok()? - i64::try_from(old).ok()? + moved;
        have.splice(at..at + old, new);
    }
    Some((have.join(end), cost))
}

/// The file inside its mod, and the mod its path names, if any:
/// `a/mods/agents/main.js`, `a/main.js`, `spaces-icons/main.js`.
fn inner(name: &str) -> (String, Option<String>) {
    let bare = name.strip_prefix("a/").or_else(|| name.strip_prefix("b/"));
    let bare = bare.unwrap_or(name);
    match IN_A_MOD.groups(bare) {
        Some(groups) => (groups.text(2).to_owned(), Some(groups.text(1).to_owned())),
        None => (bare.to_owned(), None),
    }
}

/// The new texts of a patch on this mod folder, and how badly it fits.
fn apply(files: &[FilePatch], folder: &Path) -> Option<(BTreeMap<String, String>, usize)> {
    let mut out = BTreeMap::new();
    let mut total = 0;
    for file in files {
        let (mut path, _) = inner(file.name());
        if path.split('/').any(|part| part == "..") || path.starts_with('/') {
            return None;
        }
        file.new.as_ref()?;
        if file.old.is_none() {
            if folder.join(&path).exists() {
                return None;
            }
            let lines = file.hunks.iter().flat_map(|hunk| &hunk.lines);
            let lines: Vec<&str> = lines
                .filter(|line| line.0 == '+')
                .map(|line| line.1.as_str())
                .collect();
            out.insert(path, lines.join("\n") + "\n");
            continue;
        }
        // The author's own name for the copy.
        if !folder.join(&path).is_file()
            && let Some((_, rest)) = path.split_once('/')
            && folder.join(rest).is_file()
        {
            path = rest.to_owned();
        }
        let text = match out.get(&path) {
            Some(text) => String::clone(text),
            None => read(&folder.join(&path))?,
        };
        let (text, cost) = fit(&text, &file.hunks)?;
        out.insert(path, text);
        total += cost;
    }
    Some((out, total))
}

/// `a/../b/./c` as `b/c`; what leads out of the folder keeps its `..`.
pub fn normal(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if out.last().is_some_and(|last| *last != "..") => drop(out.pop()),
            part => out.push(part),
        }
    }
    out.join("/")
}

/// A path that a file of a mod names, seen from the mod's folder.
pub fn from_file(file: &str, path: &str) -> String {
    let folder = file.rsplit_once('/').map_or("", |(folder, _)| folder);
    normal(&format!("{folder}/{path}"))
}

/// Adds the entry's own files that the patched code imports. False when one is
/// nowhere, or in several versions.
fn fill(made: &mut BTreeMap<String, String>, folder: &Path, base: &Path) -> bool {
    let is_script = |path: &String| path.ends_with(".js") || path.ends_with(".mjs");
    let mut todo: Vec<String> = made
        .keys()
        .filter(|path| is_script(path))
        .cloned()
        .collect();
    while let Some(file) = todo.pop() {
        let text = made.get(&file).cloned().unwrap_or_default();
        for import in IMPORT.all(&text) {
            let path = from_file(&file, import.text(1));
            if made.contains_key(&path) || folder.join(&path).is_file() {
                continue;
            }
            if path.starts_with("..") {
                return false;
            }
            let name = path.rsplit('/').next().unwrap_or_default().to_owned();
            let here = walk(base, &|above, name| {
                !ELSEWHERE.is_in(&below(&above.join(name), base))
            });
            let hits: BTreeSet<Option<String>> = here
                .into_iter()
                .filter(|folder| folder.files.contains(&name))
                .map(|folder| read(&folder.path.join(&name)))
                .collect();
            let mut hits = hits.into_iter();
            let (Some(Some(only)), None) = (hits.next(), hits.next()) else {
                return false;
            };
            made.insert(path.clone(), only);
            todo.push(path);
        }
    }
    true
}

/// The mod each copy is one of, as the documents' `mod.clone` commands say.
pub fn cloned(docs: &str) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    for groups in CLONE.all(docs) {
        let args = groups.text(1);
        if let (Some(name), Some(to)) = (CLONE_NAME.groups(args), CLONE_AS.groups(args)) {
            out.insert(to.text(1).to_owned(), name.text(1).to_owned());
        }
    }
    out
}

/// What the finders of changed copies look at.
pub struct Ask<'a> {
    pub base: &'a Path,
    pub docs: &'a str,
    /// The folders of Herdr's mods by name.
    pub shipped: &'a BTreeMap<String, PathBuf>,
    /// Names that are taken.
    pub have: &'a BTreeSet<String>,
    /// The mod the entry is about.
    pub lead: Option<&'a str>,
}

/// Every patch that fits, and those that fit nothing.
pub fn find(ask: &Ask<'_>) -> (Vec<Changed>, LeftOut) {
    let Ask {
        base,
        docs,
        shipped,
        have,
        lead,
    } = *ask;
    let (mut got, mut lost) = (Vec::<Changed>::new(), LeftOut::new());
    let names = cloned(docs);
    let meant = |name: &str| names.get(name).cloned().unwrap_or_else(|| name.to_owned());
    let is_patch = |name: &str| name.ends_with(".patch") || name.ends_with(".diff");
    let keep = |above: &Path, name: &str| !ASIDE.is_in(name) && !above.join(name).is_symlink();
    let spots = walk(base, &keep).into_iter().flat_map(|folder| {
        let path = folder.path;
        folder
            .files
            .into_iter()
            .map(move |name| (path.join(&name), name))
    });
    let spots = spots.filter(|(_, name)| is_patch(name) && docs.contains(name.as_str()));
    for (path, file) in spots.take(MOST_PATCHES) {
        let Some(files) = read(&path).as_deref().and_then(parse) else {
            continue;
        };
        let ends = [".js", ".mjs", ".json", ".svg", ".css", ".md"];
        let is_known = |file: &FilePatch| {
            let (name, _) = inner(file.name());
            ends.iter().any(|end| name.ends_with(end))
        };
        if !files.iter().all(is_known) {
            continue;
        }
        let place = below(&path, base);
        let low = file.to_lowercase();
        let stem = NO_WORD.split(&low);
        // patch -p1 -d mods/<name> < file
        let told = Pattern::new(format!(
            r#"mods/([\w-]+)[/`\s"']+[^\n]{{0,40}}<\s*\S*{}"#,
            literal(&file)
        ));
        let told = told.all(docs).into_iter().map(|one| one.text(1).to_owned());
        let said = files.iter().filter_map(|file| inner(file.name()).1);
        let about: BTreeSet<String> = told.chain(said).map(|name| meant(&name)).collect();
        let named: Vec<&String> = about
            .iter()
            .filter(|name| shipped.contains_key(*name))
            .collect();
        if !about.is_empty() && named.is_empty() {
            if about.iter().any(|name| have.contains(name)) {
                let all: Vec<&str> = about.iter().map(String::as_str).collect();
                let all = all.join(", ");
                lost.push((place, format!("it changes {}", head(&all, 80))));
            }
            continue;
        }
        let tried: Vec<&String> = if named.is_empty() {
            shipped.keys().collect()
        } else {
            named
        };
        let fits = tried.into_iter().filter_map(|name| {
            let (made, cost) = apply(&files, shipped.get(name)?)?;
            Some(((!stem.contains(&name.as_str()), cost, name), made))
        });
        let Some(((_, _, of), mut made)) = fits.min_by_key(|(rank, _)| *rank) else {
            lost.push((place, "it does not fit this version of Herdr".to_owned()));
            continue;
        };
        let folder = shipped.get(of).map(PathBuf::as_path).unwrap_or(base);
        if !fill(&mut made, folder, base) {
            let why = "it needs a file that the entry does not have";
            lost.push((place, why.to_owned()));
            continue;
        }
        if got.iter().any(|one| one.of == *of) {
            continue;
        }
        let named = names
            .iter()
            .find(|(to, name)| *name == of && !have.contains(*to));
        let name = named.map_or_else(
            || format!("{of}-{}", lead.unwrap_or("changed")),
            |(to, _)| to.clone(),
        );
        if !have.contains(&name) {
            got.push(Changed {
                name,
                of: of.clone(),
                files: made,
                by: place,
            });
        }
    }
    (got, lost)
}

#[cfg(test)]
#[path = "patches_tests.rs"]
mod tests;
