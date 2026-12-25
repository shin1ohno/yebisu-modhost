//! The files of a repository, read and never run.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    rc::Rc,
};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    json,
    layout::{Part, SKIP, Spot, is_node, refs, tidy},
    shown::tree_parts,
    text::{self, patterns},
};
use crate::Result;

patterns! {
    /// Layouts that are not meant for people.
    TEST = r"test|fixture|golden|backup|broken|\bold\b|spec";
    /// Folders with copies of mods that are not the mod.
    FIXTURE = r"(?i)(^|/)(tests?|fixtures?|__tests__|golden|backups?|old|archive)(/|$)";
}

const MOST_LAYOUT_BYTES: u64 = 400_000;

pub fn is_fixture(path: &str) -> bool {
    FIXTURE.is_in(path)
}

pub fn is_test(path: &str) -> bool {
    TEST.is_in(&path.to_lowercase())
}

/// The names in a folder, sorted.
pub fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// A folder with the names in it: folders, links to folders included, and
/// everything else.
pub struct Folder {
    pub path: PathBuf,
    pub folders: Vec<String>,
    pub files: Vec<String>,
}

/// The folder and everything below it, from the top down. Links are not
/// followed; nothing is seen below a folder that `keep` refuses.
pub fn walk(top: &Path, keep: &dyn Fn(&Path, &str) -> bool) -> Vec<Folder> {
    let mut out = Vec::new();
    walk_into(top, keep, &mut out);
    out
}

fn walk_into(path: &Path, keep: &dyn Fn(&Path, &str) -> bool, out: &mut Vec<Folder>) {
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    let (mut folders, mut files, mut below) = (Vec::new(), Vec::new(), Vec::new());
    for entry in entries.flatten() {
        let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else {
            continue;
        };
        if kind.is_dir() || kind.is_symlink() && entry.path().is_dir() {
            if keep(path, &name) {
                if kind.is_dir() {
                    below.push(name.clone());
                }
                folders.push(name);
            }
        } else {
            files.push(name);
        }
    }
    folders.sort();
    files.sort();
    below.sort();
    out.push(Folder {
        path: path.to_owned(),
        folders,
        files,
    });
    for name in below {
        walk_into(&path.join(name), keep, out);
    }
}

fn is_own(_: &Path, name: &str) -> bool {
    !SKIP.contains(&name)
}

/// The path below `top` with slashes.
pub fn below(path: &Path, top: &Path) -> String {
    let parts: Vec<_> = path
        .strip_prefix(top)
        .unwrap_or(path)
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

/// Hash of the files of a mod, so that the same mod is installed once. Files
/// that editors want beside a mod do not count, nor do links.
pub fn tree_hash(folder: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    for part in walk(folder, &is_own) {
        for name in part.files {
            let path = part.path.join(&name);
            if ["gpui-kit.d.ts", "jsconfig.json"].contains(&name.as_str()) || path.is_symlink() {
                continue;
            }
            hash.update(below(&path, folder));
            hash.update([0]);
            hash_file(&path, &mut hash)?;
            hash.update([0]);
        }
    }
    let mut text = hex(&hash.finalize());
    text.truncate(16);
    Ok(text)
}

pub fn hash_file(path: &Path, hash: &mut Sha256) -> Result<()> {
    let mut file = fs::File::open(path)?;
    let mut buffer = vec![0; 64 << 10];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        hash.update(&buffer[..count]);
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// All scripts of a mod, one after the other.
pub fn sources(folder: &Path) -> String {
    let mut scripts = Vec::new();
    for part in walk(folder, &is_own) {
        for name in part.files {
            let path = part.path.join(&name);
            if (name.ends_with(".js") || name.ends_with(".mjs")) && !path.is_symlink() {
                scripts.extend(text::read(&path));
            }
        }
    }
    scripts.join("\n")
}

pub fn has_code(folder: &Path) -> bool {
    folder.join("main.js").is_file() || folder.join("link.js").is_file()
}

/// A layout file with its path in the repository.
type LayoutFile = (String, Value);

/// The folders of mods by their name.
type Folders = BTreeMap<String, Vec<PathBuf>>;

/// Remembers what was read of the repositories of one plan.
#[derive(Default)]
pub struct Reader {
    layouts: RefCell<HashMap<PathBuf, Rc<Vec<LayoutFile>>>>,
    folders: RefCell<HashMap<PathBuf, Rc<Folders>>>,
}

/// Where the author's own layout has a mod.
pub struct Shown {
    pub file: String,
    pub parts: Vec<Part>,
    /// Not when only a test shows it, or only as a block without size.
    pub is_sure: bool,
}

impl Reader {
    /// All layout files of a repository, the ones people install first.
    pub fn layouts(&self, root: &Path) -> Rc<Vec<LayoutFile>> {
        if let Some(known) = self.layouts.borrow().get(root) {
            return known.clone();
        }
        let is_followed =
            |above: &Path, name: &str| is_own(above, name) && !above.join(name).is_symlink();
        let mut out = Vec::new();
        for part in walk(root, &is_followed) {
            for name in part.files {
                let path = part.path.join(&name);
                if is_layout_file(&path, &name)
                    && let Some(layout) = json::load(&path)
                    && is_node(&layout)
                {
                    out.push((below(&path, root), layout));
                }
            }
        }
        out.sort_by_cached_key(|(file, _)| {
            let depth = file.split('/').count();
            let is_layouts = file.split('/').any(|part| part == "layouts");
            (is_test(file), !is_layouts, depth, file.clone())
        });
        let out = Rc::new(out);
        self.layouts
            .borrow_mut()
            .insert(root.to_owned(), out.clone());
        out
    }

    /// Copies the mod's place from the author's own layout: first from one
    /// where it can be seen, then from one beside the entry.
    pub fn from_layouts(
        &self,
        root: &Path,
        path: &str,
        name: &str,
        piece: Option<Spot>,
    ) -> Option<Shown> {
        let mut best: Option<((bool, bool, usize), Shown)> = None;
        for (file, layout) in self.layouts(root).iter() {
            if !refs(layout).contains(&name) {
                continue;
            }
            let parts = tidy(tree_parts(layout, name, piece));
            if parts.is_empty() {
                continue;
            }
            let near = match path {
                "" => 0,
                path => common_start(file, &format!("{path}/")),
            };
            let is_seen = parts
                .iter()
                .any(|part| !["watch", "link"].contains(&part.at));
            let is_real = !is_test(file);
            let score = (is_seen, is_real, near);
            if best.as_ref().is_none_or(|(most, _)| score > *most) {
                let shown = Shown {
                    file: file.clone(),
                    parts,
                    is_sure: is_seen && is_real,
                };
                best = Some((score, shown));
            }
        }
        best.map(|(_, shown)| shown)
    }

    /// Every folder of a repository that is a mod: real ones before test
    /// copies, inside `mods` before elsewhere.
    pub fn folders(&self, root: &Path) -> Rc<Folders> {
        if let Some(known) = self.folders.borrow().get(root) {
            return known.clone();
        }
        let is_followed = |above: &Path, name: &str| {
            is_own(above, name) && !name.starts_with('.') && !above.join(name).is_symlink()
        };
        let mut out = Folders::new();
        for part in walk(root, &is_followed) {
            let in_mods = part.path.file_name().is_some_and(|name| name == "mods");
            for name in part.folders {
                let path = part.path.join(&name);
                if has_code(&path) && (in_mods || path.join("mod.json").is_file()) {
                    out.entry(name).or_default().push(path);
                }
            }
        }
        for paths in out.values_mut() {
            paths.sort_by_cached_key(|path| {
                let file = below(path, root);
                (
                    is_fixture(&file),
                    !is_in_mods(path),
                    text::length(&file),
                    file,
                )
            });
        }
        let out = Rc::new(out);
        self.folders
            .borrow_mut()
            .insert(root.to_owned(), out.clone());
        out
    }

    /// The folder of a mod in this repository, of several the one closest to
    /// `base`.
    pub fn in_repository(&self, root: &Path, base: &Path, name: &str) -> Option<PathBuf> {
        let folders = self.folders(root);
        let paths = folders.get(name)?;
        let real: Vec<&PathBuf> = paths
            .iter()
            .filter(|path| !is_fixture(&below(path, root)))
            .collect();
        let candidates = if real.is_empty() {
            paths.iter().collect()
        } else {
            real
        };
        let base = below(base, root);
        let score = |path: &PathBuf| {
            let file = below(path, root);
            (
                text::length(&common_path(&file, &base)),
                is_in_mods(path),
                std::cmp::Reverse(text::length(&file)),
            )
        };
        let mut best: Option<(_, &PathBuf)> = None;
        for path in candidates {
            let score = score(path);
            if best.as_ref().is_none_or(|(most, _)| score > *most) {
                best = Some((score, path));
            }
        }
        best.map(|(_, path)| path.clone())
    }
}

fn is_in_mods(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name == "mods")
}

fn is_layout_file(path: &Path, name: &str) -> bool {
    let others = [
        "mod.json",
        "package.json",
        "package-lock.json",
        "keys.json",
        "tsconfig.json",
    ];
    name.ends_with(".json")
        && !others.contains(&name)
        && !path.is_symlink()
        && fs::metadata(path).is_ok_and(|about| about.len() <= MOST_LAYOUT_BYTES)
}

fn common_start(one: &str, other: &str) -> usize {
    one.chars()
        .zip(other.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

/// The folders two paths share.
fn common_path(one: &str, other: &str) -> String {
    let shared: Vec<_> = one
        .split('/')
        .zip(other.split('/'))
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a)
        .collect();
    shared.join("/")
}
