//! A layout without the blocks that show a mod nobody has, and without option
//! patches for them. Herdr's own pieces stand in where they can.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::{
    json::{Dict, is_true, list, text},
    layout::{Spot, content, shown_mod, walk},
    names::{by_id, by_name, shipped_piece},
};

/// Which mods Herdr's own pieces stand in for.
pub type Stood = IndexMap<Spot, String>;

/// Blocks that one of Herdr's own can take.
const PIECES: [Spot; 7] = [
    "spaces",
    "agents",
    "tabs",
    "side-top",
    "side-foot",
    "files",
    "changes",
];
const LISTS: [Spot; 2] = ["spaces", "agents"];

/// Where a block that nobody has is one of Herdr's own pieces by its id or name,
/// and no other block shows that piece, the shipped mod stands in, as in `main`:
/// without the lists and the tab bar nobody could change the space or the tab.
pub fn prune(layout: &Value, gone: &BTreeSet<String>, main: &Value) -> (Value, Stood) {
    let is_gone = |name: Option<&str>| name.is_some_and(|name| gone.contains(name));
    let own: BTreeMap<Spot, Value> = walk(main)
        .iter()
        .filter_map(|way| way.last())
        .filter(|step| shown_mod(step.node).is_some())
        .filter_map(|step| Some((shipped_piece(step.node)?, content(step.node).clone())))
        .collect();
    let mut shown: BTreeSet<Spot> = walk(layout)
        .iter()
        .filter_map(|way| way.last())
        .filter(|step| is_true(Some(content(step.node))) && !is_gone(shown_mod(step.node)))
        .filter_map(|step| shipped_piece(step.node))
        .collect();
    let mut stood = Stood::new();
    let mut cleaned = layout.clone();
    for way in walk(layout) {
        let Some(node) = way.last().map(|step| step.node) else {
            continue;
        };
        let Some(name) = shown_mod(node).filter(|name| gone.contains(*name)) else {
            continue;
        };
        let piece = by_id(text(node, "id").unwrap_or_default()).or_else(|| by_name(name, None));
        let piece = match piece {
            Some("sidebar") => "lists",
            Some(piece) => piece,
            None => continue,
        };
        let has_lists = LISTS.iter().all(|list| own.contains_key(list));
        if piece == "lists" && has_lists && !LISTS.iter().any(|list| shown.contains(list)) {
            shown.extend(["lists", "spaces", "agents"]);
        } else if PIECES.contains(&piece) && own.contains_key(piece) && !shown.contains(piece) {
            shown.insert(piece);
        } else {
            continue;
        }
        stood.insert(piece, name.to_owned());
        let mut path = way.iter().filter_map(|step| step.child);
        let node = path.try_fold(&mut cleaned, |node, child| {
            node.get_mut("children")?.get_mut(child)
        });
        if let Some(node) = node {
            stand_in(node, piece, &own);
        }
    }
    (clean_all(cleaned, gone), stood)
}

/// Herdr's own content in a block.
fn stand_in(node: &mut Value, piece: Spot, own: &BTreeMap<Spot, Value>) {
    if piece != "lists" {
        node["content"] = own.get(piece).cloned().unwrap_or_default();
        return;
    }
    if let Some(node) = node.as_object_mut() {
        node.shift_remove("content");
    }
    node["type"] = "column".into();
    let lists = LISTS.iter().map(|list| {
        json!({"id": list, "type": "block", "size": {"weight": 1}, "min": 90,
            "content": own.get(list)})
    });
    node["children"] = lists.collect();
}

fn clean_all(layout: Value, gone: &BTreeSet<String>) -> Value {
    let mut layout = layout;
    let is_gone = |name: Option<&str>| name.is_some_and(|name| gone.contains(name));
    clean(&mut layout, &is_gone);
    for field in ["toast", "terminal_menu"] {
        if is_gone(text(&layout, field))
            && let Some(root) = layout.as_object_mut()
        {
            root.shift_remove(field);
        }
    }
    if let Some(Value::Array(handlers)) = layout.get_mut("link_handlers") {
        handlers.retain(|name| !is_gone(name.as_str()));
    }
    let mut ids = BTreeSet::new();
    collect_ids(&layout, &mut ids);
    if let Some(Value::Object(options)) = layout.get_mut("options") {
        for option in options.values_mut() {
            if let Some(Value::Object(set)) = option.get_mut("set") {
                for patches in set.values_mut().filter_map(Value::as_object_mut) {
                    patches.retain(|id, _| ids.contains(id));
                }
            }
        }
    }
    layout
}

fn clean(node: &mut Value, is_gone: &dyn Fn(Option<&str>) -> bool) {
    let has_header =
        |pane: Option<&Dict>| is_gone(pane.and_then(|pane| pane.get("header")).and_then(shown_mod));
    if let Some(Value::Object(pane)) = node.pointer_mut("/content/pane")
        && has_header(Some(pane))
    {
        pane.shift_remove("header");
    }
    if let Some(header) = node.get_mut("header")
        && is_gone(shown_mod(header))
    {
        header["content"] = "tabs".into();
    }
    if let Some(Value::Array(floats)) = node.get_mut("floating") {
        floats.retain(|float| !is_gone(shown_mod(float)));
    }
    if let Some(Value::Array(children)) = node.get_mut("children") {
        children.retain(|child| !is_gone(shown_mod(child)));
        children.iter_mut().for_each(|child| clean(child, is_gone));
        let active = node.get("active").filter(|active| is_true(Some(active)));
        let is_there = list(node, "children")
            .iter()
            .any(|child| child.get("id") == active);
        if active.is_some()
            && !is_there
            && let Some(node) = node.as_object_mut()
        {
            node.shift_remove("active");
        }
    }
}

fn collect_ids(node: &Value, out: &mut BTreeSet<String>) {
    out.extend(text(node, "id").map(str::to_owned));
    let floats = list(node, "floating").iter();
    out.extend(floats.filter_map(|float| text(float, "id").map(str::to_owned)));
    for child in list(node, "children") {
        collect_ids(child, out);
    }
}
