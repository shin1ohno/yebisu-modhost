//! What a mod's scripts tell about its place.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

use super::{
    files::names,
    layout::Spot,
    text::{Pattern, literal, patterns, strip},
};
use crate::tree::{Room, Tree};

patterns! {
    SPACES = r"\s+";
    PROPS_LIST = r"\{([^{}]{0,200})\}\s*=\s*(?:this\.\w+\s*=\s*)?(?:herdr\.)?props\(\)";
    TOAST_WORD = r"\b(title|body|level|action|timeout|icon)\b";
    TOAST_PROP = r"props\(\)\??\.(title|body|level|action|timeout)\b";
    PANE_PROP = r"props\(\)\??\.pane\b|\{[^{}]*\bpane\b[^{}]*\}\s*=\s*(?:herdr\.)?props\(\)";
    OVERLAY_PROP = r"props\(\)\??\.overlay|\boverlay\b[^{}]*\}\s*=\s*(?:herdr\.)?props\(\)";
    OVERLAY_ONLY = r"props\(\)\??\.overlay";
    PANE_NEAR = r"props\(\)[^;\n]{0,40}\bpane\b";
    OVERLAY = r"\boverlay\b";
    PLACEMENT = r"(?:^|[^\w.])placement\(";
    COMMAND = r#"["'`](tab|space|agent)\.(select|close|new|move|focus|rename)\b"#;
    DRAG = r"window_drag|win-close|window\.minimize|buttons";
    SPACES_CALL = r"\bspaces\(\)";
    CHILD = r"\.child(?:ren)?\(";
    RENDER = r"\brender\s*\(";
    EMPTY_RENDER = r"\brender\s*\([^)]*\)\s*\{\s*(?://[^\n]*\n\s*)*return\s+(?:null|div\(\)(?:\.(?:id|size|w|h|hidden|size_0)\([^)]*\))*)\s*;?\s*\}";
    LAYOUT_CALL = r#"layout\.(?:toggle|show|hide|resize)["'`]\s*,\s*\{\s*["']?id["']?\s*:\s*["'`]([\w-]+)["'`]"#;
    LAYOUT_CHILD = r#"child\s*:\s*["'`]([\w-]+)["'`]"#;

    USES_TABS = r"\btab\.(select|close)\b";
    USES_SPACES = r"\bspace\.(select|focus|new)\b";
    USES_AGENTS = r"\bagent\.(focus|select|pin)\b|\bpane\.focus\b";
    USES_PROPS = r"props\(\)";
    USES_FILES = r"readTextFile|readdir|ls-files|\bfiles\b";
    USES_GIT = r"\bgit\b";
    USES_RENDER = r"\brender\b";
    USES_CLOSE = r"closeOverlay";
}

fn lines(text: &str) -> HashSet<String> {
    text.split('\n')
        .map(strip)
        .filter(|line| line.chars().count() > 24)
        .filter(|line| {
            !["//", "*", "import"]
                .iter()
                .any(|start| line.starts_with(start))
        })
        .map(|line| SPACES.replace(line, |_| " ".to_owned()))
        .collect()
}

/// The lines only one shipped mod has. A gallery mod that holds most of them is
/// a copy, whatever its mod.json says.
#[derive(Clone, Debug, Default)]
pub struct Prints(BTreeMap<String, HashSet<String>>);

/// The shipped mod some code was copied from, and the share of it still there.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub of: String,
    pub share: f64,
}

impl Prints {
    pub fn read(mods: &Path) -> Self {
        let all: BTreeMap<String, HashSet<String>> = names(mods)
            .into_iter()
            .map(|name| {
                let folder = mods.join(&name);
                let mut room = Room::default();
                let files = Tree::list(&folder, mods, &mut room);
                let scripts = files.and_then(|files| files.scripts(&folder, &mut room));
                let lines = lines(&scripts.unwrap_or_default());
                (name, lines)
            })
            .collect();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for line in all.values().flatten() {
            *counts.entry(line).or_default() += 1;
        }
        let own = all.iter().map(|(name, lines)| {
            let own = lines
                .iter()
                .filter(|line| counts.get(line.as_str()) == Some(&1))
                .cloned()
                .collect();
            (name.clone(), own)
        });
        Self(own.collect())
    }

    pub fn copy_of(&self, script: &str) -> Option<Copy> {
        let mine = lines(script);
        let mut best: Option<(usize, Copy)> = None;
        for (name, prints) in &self.0 {
            if prints.len() < 9 {
                continue;
            }
            let same = prints.iter().filter(|line| mine.contains(*line)).count();
            let share = same as f64 / prints.len() as f64;
            let is_copy =
                same >= 9 && share >= 0.4 && same as f64 / mine.len().max(1) as f64 >= 0.08;
            if is_copy && best.as_ref().is_none_or(|(most, _)| same > *most) {
                let of = name.clone();
                best = Some((same, Copy { of, share }));
            }
        }
        best.map(|(_, copy)| copy)
    }
}

/// Whether the mod opens itself as an overlay.
pub fn opens_itself(script: &str, name: &str) -> bool {
    let name = literal(name);
    Pattern::new(format!(
        r#"openOverlay\(\s*\{{[^}}]{{0,200}}\bmod\s*:\s*(?:["'`]{name}["'`]|MOD\b|NAME\b|SELF\b|ME\b)"#
    ))
    .is_in(script)
}

/// What the code reads: Herdr hands a toast, a menu and a pane header their own
/// props.
pub fn by_code(script: &str) -> Option<Spot> {
    let lists: Vec<_> = PROPS_LIST
        .all(script)
        .iter()
        .map(|groups| groups.text(1))
        .collect();
    let lists = lists.join(" ");
    let mut words: BTreeSet<&str> = TOAST_WORD
        .all(&lists)
        .iter()
        .map(|groups| groups.text(1))
        .collect();
    words.extend(TOAST_PROP.all(script).iter().map(|groups| groups.text(1)));
    let telling = ["title", "body", "level", "action"];
    let told = telling.iter().filter(|word| words.contains(*word)).count();
    if told >= 3 && script.contains("closeOverlay") {
        return Some("toast");
    }
    if PANE_PROP.is_in(script) && !OVERLAY_PROP.is_in(script)
        || PANE_NEAR.is_in(script) && !OVERLAY.is_in(script)
    {
        return Some("header");
    }
    if PLACEMENT.is_in(script) {
        return Some("float");
    }
    let commands: BTreeSet<(&str, &str)> = COMMAND
        .all(script)
        .iter()
        .map(|groups| (groups.text(1), groups.text(2)))
        .collect();
    let has = |what, does| commands.contains(&(what, does));
    let is_tabs = has("tab", "select")
        && has("tab", "close")
        && has("tab", "new")
        && (DRAG.is_in(script) || has("tab", "move"))
        && !has("space", "new");
    if is_tabs {
        return Some("tabs");
    }
    let is_spaces = has("space", "select")
        && (has("space", "new") || has("space", "move"))
        && SPACES_CALL.is_in(script)
        && !OVERLAY_ONLY.is_in(script);
    is_spaces.then_some("spaces")
}

/// Spots that need a word from the code too.
pub const CONFIRMED: [Spot; 9] = [
    "tabs", "spaces", "agents", "header", "sidebar", "files", "changes", "status", "toast",
];

pub fn confirms(script: &str, spot: Spot) -> bool {
    let pattern: &Pattern = match spot {
        "tabs" => &USES_TABS,
        "spaces" => &USES_SPACES,
        "agents" => &USES_AGENTS,
        "header" => &USES_PROPS,
        "sidebar" => &SPACES_CALL,
        "files" => &USES_FILES,
        "changes" => &USES_GIT,
        "status" => &USES_RENDER,
        "toast" => &USES_CLOSE,
        _ => return false,
    };
    pattern.is_in(script)
}

/// Whether the view of a mod is empty as far as its code tells.
pub fn has_empty_view(script: &str) -> Option<bool> {
    if CHILD.all(script).len() > 6 {
        return Some(false);
    }
    (EMPTY_RENDER.is_in(script) && RENDER.all(script).len() == 1).then_some(true)
}

/// The id the code asks the layout for, when Herdr's own window has none like it.
pub fn layout_id(script: &str, taken: &[&str]) -> Option<String> {
    LAYOUT_CALL
        .all(script)
        .into_iter()
        .chain(LAYOUT_CHILD.all(script))
        .map(|groups| groups.text(1))
        .find(|id| !taken.contains(id))
        .map(str::to_owned)
}

#[cfg(test)]
#[path = "code_tests.rs"]
mod tests;
