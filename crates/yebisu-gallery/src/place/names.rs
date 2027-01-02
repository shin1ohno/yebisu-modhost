//! What names, ids and shipped mods stand for.

use serde_json::Value;

use super::{
    json::{is_true, text},
    layout::{Spot, content, props, shown_mod},
    text::{Pattern, patterns, strip},
};

/// A shipped mod and the piece of the window it is.
const PIECES: [(&str, Spot); 15] = [
    ("spaces", "spaces"),
    ("agents", "agents"),
    ("tabs", "tabs"),
    ("sheet-tabs", "tabs"),
    ("terminals-bar", "tabs"),
    ("pane", "header"),
    ("sheet-pane", "header"),
    ("terminals-pane", "header"),
    ("files", "files"),
    ("changes", "changes"),
    ("workspace-chrome", "side-top"),
    ("workspace-status", "status"),
    ("sheet-side", "sidebar"),
    ("toast", "toast"),
    ("menu", "menu"),
];

/// Shipped mods that open over the window.
pub const OVERLAYS: [&str; 8] = [
    "new-menu",
    "picker",
    "prompt",
    "confirm",
    "help",
    "machine-add",
    "peek",
    "worktree",
];

/// The parts of the shipped sidebar.
pub const SHEET_PARTS: [(&str, Spot); 4] = [
    ("top", "side-top"),
    ("spaces", "spaces"),
    ("agents", "agents"),
    ("foot", "side-foot"),
];

pub fn piece(shipped: &str) -> Option<Spot> {
    find(&PIECES, shipped)
}

pub fn sheet_part(part: &str) -> Option<Spot> {
    find(&SHEET_PARTS, part)
}

fn find(table: &[(&str, Spot)], name: &str) -> Option<Spot> {
    table
        .iter()
        .find(|(of, _)| *of == name)
        .map(|(_, spot)| *spot)
}

patterns! {
    GAPS = r"[_\s.]+";
    CAMEL = r"([a-z])([A-Z])";
    ENDING = r"[-_](v?\d+|copy|plus|pro|mod|custom|names?|colou?rs?|icons?|x|lite|ext|new|alt|pm|dnd|alerts?)$";
    TOAST = r"(^|[-_])toasts?$";
    HEADER = r"(^|[-_])(pane|terminal)-?(header|head|title|bar)$|(^|[-_])pane$|(^|[-_])headers?$";

    TABS_ID = r"(^|-)(tabs|tabs?-?(bar|strip|row|list|line)|tabbar|tabstrip)$";
    SPACES_ID = r"(^|-)(spaces|spaces?-?(list|tree|panel|sidebar|side)|workspaces?-(list|tree|sidebar))$";
    AGENTS_ID = r"(^|-)(agents|agents?-?(list|panel|sidebar|side))$";
    SIDE_TOP_ID = r"(^|-)(side-?(top|head|header|brand)|sidebar-(top|head|header|brand)|brand)$";
    SIDE_FOOT_ID = r"(^|-)(side-?foot(er)?|sidebar-foot(er)?)$";
    SIDEBAR_ID = r"(^|-)(side-?bar)$";
    LISTS_ID = r"^side-?bar-lists?$";
    STATUS_ID = r"(^|-)status(-?(bar|line|row))?$";
    FILES_ID = r"^files?(-(panel|tree|explorer))?$";
    CHANGES_ID = r"^(changes|git-?changes)(-panel)?$";
    TOP_BAR_ID = r"(^|-)(title-?bar|top-?bar|menu-?bar)$";
    RAIL_ID = r"^(rail|activity-?bar)$";
}

/// The piece a block id or a mod name stands for.
pub fn by_id(id: &str) -> Option<Spot> {
    let id = GAPS.replace(&id.to_lowercase(), |_| "-".to_owned());
    let table: [(&Pattern, Spot); 12] = [
        (&TABS_ID, "tabs"),
        (&SPACES_ID, "spaces"),
        (&AGENTS_ID, "agents"),
        (&SIDE_TOP_ID, "side-top"),
        (&SIDE_FOOT_ID, "side-foot"),
        (&SIDEBAR_ID, "sidebar"),
        (&LISTS_ID, "lists"),
        (&STATUS_ID, "status"),
        (&FILES_ID, "files"),
        (&CHANGES_ID, "changes"),
        (&TOP_BAR_ID, "top-bar"),
        (&RAIL_ID, "rail"),
    ];
    let hit = table.into_iter().find(|(pattern, _)| pattern.is_in(&id));
    hit.map(|(_, spot)| spot)
}

/// The piece a mod's folder name, or its title in mod.json, says it is. Endings
/// count, not every word: `agent-tabs` is a tab bar.
pub fn by_name(name: &str, title: Option<&str>) -> Option<Spot> {
    let name = CAMEL.replace(name, |groups| {
        format!("{}-{}", groups.text(1), groups.text(2))
    });
    let name = ENDING.replace(&name.to_lowercase(), |_| String::new());
    if TOAST.is_in(&name) {
        return Some("toast");
    }
    if HEADER.is_in(&name) {
        return Some("header");
    }
    by_id(&name).or_else(|| by_title(title?))
}

fn by_title(title: &str) -> Option<Spot> {
    Some(match strip(title).to_lowercase().as_str() {
        "tabs" | "tab bar" => "tabs",
        "spaces" => "spaces",
        "agents" => "agents",
        "sidebar" => "sidebar",
        "status bar" => "status",
        "pane header" => "header",
        "files" => "files",
        "changes" => "changes",
        "notifications" => "toast",
        _ => return None,
    })
}

/// The piece that a layout node with a shipped mod, or a telling id, is.
pub fn shipped_piece(node: &Value) -> Option<Spot> {
    let name = shown_mod(node);
    if name == Some("sheet-side") {
        let part = props(node).and_then(|props| props.get("part")?.as_str());
        return Some(part.and_then(sheet_part).unwrap_or("spaces"));
    }
    if name == Some("workspace-chrome") {
        let is_foot = is_true(content(node).pointer("/props/footer"));
        return Some(if is_foot { "side-foot" } else { "side-top" });
    }
    name.and_then(piece)
        .or_else(|| by_id(text(node, "id").unwrap_or_default()))
        .or_else(|| by_name(name?, None))
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
