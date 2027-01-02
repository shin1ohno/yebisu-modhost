//! Mods that belong together: the finished package a folder is the source of, the
//! layout its author calls the finished one, and guides the documents link to.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde_json::Value;

use super::{
    docs::flow,
    files::{Reader, below, is_test, names},
    json::is_true,
    layout::{content, refs, walk},
    text::{self, Pattern, head, literal, patterns, tail},
};

patterns! {
    READY = r"(?i)\b(?:whole|complete|full|entire|ready[- ]made|finished) (?:set|layout|window|pack|package)\b|\bready(?:-to-use)? layout\b|\bset as a (?:ready )?layout\b";
    SENTENCES = r"\n|(?<=[.!?])\s(?=[A-Z`*])";
    LINKED = r"\]\(([\w./-]+\.md)(?:#[^)]*)?\)";
    GUIDE = r"(?i)layout|install|setup|plac|guide|integrat|usage";
    HAS_TREE = r#""type"\s*:\s*"(block|row|column)""#;
}

/// Characters of one guide that are read.
const MOST_OF_A_GUIDE: usize = 200_000;
const MOST_GUIDES: usize = 3;

fn shows_terminals(layout: &Value) -> bool {
    let ways = walk(layout);
    let mut nodes = ways.iter().filter_map(|way| way.last());
    nodes.any(|step| is_true(content(step.node).get("tab")))
}

fn mods_of(folder: &Path) -> BTreeSet<String> {
    let mods = folder.join("mods");
    let all = names(&mods).into_iter();
    all.filter(|name| mods.join(name).join("main.js").is_file())
        .collect()
}

fn others<'v>(layout: &'v Value, shipped: &BTreeSet<String>) -> BTreeSet<&'v str> {
    let named = refs(layout).into_iter();
    named.filter(|name| !shipped.contains(*name)).collect()
}

/// A finished package: its folder below the repository, and its layout files.
pub struct Package {
    pub folder: String,
    pub layouts: Vec<String>,
}

/// The author's finished package this folder is the source of. The folder holds a
/// set of mods but no layout; another folder of the repository holds all of them
/// again, with a layout made of nothing else.
pub fn package(
    reader: &Reader,
    root: &Path,
    base: &Path,
    shipped: &BTreeSet<String>,
) -> Option<Package> {
    let own = mods_of(base);
    if own.len() < 3 {
        return None;
    }
    let base = below(base, root);
    let is_here =
        |folder: &str| folder == base || base.is_empty() || folder.starts_with(&format!("{base}/"));
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut first = None;
    for (file, layout) in reader.layouts(root).iter() {
        let (folder, _) = file.rsplit_once('/').unwrap_or(("", file));
        let in_layouts = folder.rsplit('/').next() == Some("layouts");
        let above = folder.rsplit_once('/').map_or("", |(above, _)| above);
        let folder = if in_layouts { above } else { folder };
        if is_test(file) || !shows_terminals(layout) {
            continue;
        }
        let shown = others(layout, shipped);
        let count = shown.iter().filter(|name| own.contains(**name)).count();
        if count < 2 || count < shown.len() {
            continue;
        }
        if is_here(folder) {
            if in_layouts {
                // It has a finished layout of its own.
                return None;
            }
            continue;
        }
        if own.is_subset(&mods_of(&root.join(folder))) {
            first.get_or_insert_with(|| folder.to_owned());
            found
                .entry(folder.to_owned())
                .or_default()
                .push(file.clone());
        }
    }
    let folder = first?;
    let layouts = found.remove(&folder).unwrap_or_default();
    Some(Package { folder, layouts })
}

/// The author's layout that the documents call the finished one of the set the
/// mods belong to. Only one that shows them among others of the repository, which
/// are all there (`have`): alone in Herdr's own window they stand as well by
/// themselves.
pub fn ready_layout(
    reader: &Reader,
    root: &Path,
    docs: &str,
    own: &BTreeSet<String>,
    shipped: &BTreeSet<String>,
    have: &dyn Fn(&str) -> bool,
) -> Option<(String, Value)> {
    let docs = flow(docs);
    let said = SENTENCES.split(&docs).into_iter();
    let said: Vec<&str> = said.filter(|sentence| READY.is_in(sentence)).collect();
    if said.is_empty() {
        return None;
    }
    let layouts = reader.layouts(root);
    let hit = layouts.iter().find(|(file, layout)| {
        let named = refs(layout);
        let mut others = others(layout, shipped);
        others.retain(|name| !own.contains(*name) && !name.starts_with("frame-"));
        let is_set = named.iter().any(|name| own.contains(*name))
            && !others.is_empty()
            && others.iter().all(|name| have(name))
            && !is_test(file)
            && shows_terminals(layout);
        let name = file.rsplit('/').next().unwrap_or_default();
        is_set && {
            let named = Pattern::new(format!(r"(?<![\w-]){}\b", literal(name)));
            said.iter().any(|sentence| named.is_in(sentence))
        }
    });
    hit.cloned()
}

/// The documents and, after them, the layout guides of the same repository they
/// link to.
pub fn with_guides(docs: String, base: &Path, root: &Path) -> String {
    let Ok(top) = fs::canonicalize(root) else {
        return docs;
    };
    let mut guides = Vec::new();
    let mut seen = BTreeSet::new();
    for link in LINKED.all(&docs) {
        let before = tail(&docs[..link.all().start], 60);
        let Ok(path) = fs::canonicalize(base.join(link.text(1))) else {
            continue;
        };
        let is_ours = path.starts_with(&top) && path != top;
        if !is_ours || seen.contains(&path) || !GUIDE.is_in(&format!("{}{before}", link.text(1))) {
            continue;
        }
        let guide = text::read_doc(&path).unwrap_or_default();
        seen.insert(path);
        let guide = head(&guide, MOST_OF_A_GUIDE);
        if HAS_TREE.is_in(guide) {
            guides.push(guide.to_owned());
        }
        if guides.len() >= MOST_GUIDES {
            break;
        }
    }
    [vec![docs], guides].concat().join("\n\n")
}
