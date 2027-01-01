//! Builds a personal layout: Herdr's own window with an entry's mods in their
//! spots. Everything the person knows stays where it is; only the named piece is
//! replaced, or something is added beside it.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{
    json::{Dict, list, text},
    layout::{Part, Spot, is_single, node_px},
};

/// Two parts that cannot both be shown in one window.
pub fn clash(one: &Part, other: &Part) -> bool {
    let (a, b) = (one.at, other.at);
    if a == b && is_single(a) {
        return true;
    }
    let is_beside = |spot: Spot| ["toast", "menu", "link", "watch"].contains(&spot);
    if a == "whole" || b == "whole" {
        return !is_beside(a) && !is_beside(b);
    }
    // Two wide panels leave no room for the terminals.
    let is_pair = (a, b) == ("files", "changes") || (a, b) == ("changes", "files");
    if one.is_large() && other.is_large() && !is_pair && (a == "bottom") == (b == "bottom") {
        return true;
    }
    holds(a, b) || holds(b, a)
}

/// Whether the first spot takes the room of the second.
fn holds(spot: Spot, other: Spot) -> bool {
    match spot {
        "sidebar" => ["spaces", "agents", "lists", "side-top", "side-foot"].contains(&other),
        "lists" => ["spaces", "agents"].contains(&other),
        _ => false,
    }
}

/// What the sidebar leaves of a landscape iPad, which is 1194 points wide.
const WORK: f64 = 918.0;

/// The layout with these parts in Herdr's own window. Like any clone it says whose
/// `version` it is one of: mods that change layouts leave alone what does not.
pub fn build(main: &Value, parts: &[Part], title: &str, version: Option<&str>) -> Value {
    let mut window = Window::new(main, title);
    if let Some(version) = version {
        window.root["cloned_from"] = json!({"name": "main", "version": version});
    }
    let mut parts: Vec<&Part> = parts.iter().collect();
    parts.sort_by_key(|part| match part.at {
        "whole" => 0,
        "sidebar" | "lists" | "tabs" => 1,
        _ => 2,
    });
    for part in parts {
        window.add(part);
    }
    window.root
}

struct Window {
    root: Value,
    used: BTreeSet<String>,
    /// The row the tab bar stands in, once there is one.
    tab_row: Option<String>,
    /// The row of status chips.
    chips: Option<String>,
    /// The column with the terminals and what stands below them.
    below: Option<String>,
}

/// A size out of a spot's bounds is no size of a window.
fn size_in(size: Option<f64>, or: f64, low: f64, high: f64) -> f64 {
    size.filter(|px| *px != 0.0)
        .unwrap_or(or)
        .max(low)
        .min(high)
}

fn px(size: f64) -> Value {
    json!({"px": size})
}

fn content(part: &Part) -> Value {
    let mut out = json!({"mod": part.of});
    if let Some(props) = part.props.as_ref().filter(|props| !props.is_empty()) {
        out["props"] = props.clone().into();
    }
    out
}

fn collect_ids(node: &Value, out: &mut BTreeSet<String>) {
    out.extend(text(node, "id").map(str::to_owned));
    for child in list(node, "children") {
        collect_ids(child, out);
    }
}

fn find<'v>(node: &'v mut Value, id: &str) -> Option<&'v mut Value> {
    if text(node, "id") == Some(id) {
        return Some(node);
    }
    node.get_mut("children")?
        .as_array_mut()?
        .iter_mut()
        .find_map(|child| find(child, id))
}

fn remove(node: &mut Value, field: &str) {
    if let Some(node) = node.as_object_mut() {
        node.shift_remove(field);
    }
}

fn place_of(children: &[Value], id: &str) -> Option<usize> {
    children
        .iter()
        .position(|child| text(child, "id") == Some(id))
}

impl Window {
    fn new(main: &Value, title: &str) -> Self {
        let mut root = main.clone();
        if let Some(root) = root.as_object_mut() {
            root.insert("title".to_owned(), title.into());
        }
        let mut used = BTreeSet::new();
        collect_ids(&root, &mut used);
        Self {
            root,
            used,
            tab_row: None,
            chips: None,
            below: None,
        }
    }

    fn fresh(&mut self, want: Option<&str>) -> String {
        let want = want.filter(|want| !want.is_empty()).unwrap_or("gallery");
        let mut name = want.to_owned();
        let mut count = 1;
        while self.used.contains(&name) {
            count += 1;
            name = format!("{want}-{count}");
        }
        self.used.insert(name.clone());
        name
    }

    fn block(&mut self, part: &Part, size: Option<f64>, has_own_id: bool) -> Value {
        let id = self.fresh(part.id.as_deref().filter(|_| has_own_id));
        let mut out = Dict::new();
        let mut put = |key: &str, value: Value| {
            out.insert(key.to_owned(), value);
        };
        put("id", id.into());
        put("type", "block".into());
        if let Some(size) = size {
            put("size", px(size));
        }
        let bound = |value: &Option<Value>, fits: &dyn Fn(f64, f64) -> bool| {
            let value = value.clone()?;
            let limit = value.as_f64()?;
            size.is_none_or(|size| fits(limit, size)).then_some(value)
        };
        if let Some(min) = bound(&part.min, &|min, size| min <= size) {
            put("min", min);
        }
        if let Some(max) = bound(&part.max, &|max, size| max >= size) {
            put("max", max);
        }
        if part.window_drag {
            put("window_drag", true.into());
        }
        if let Some(padding) = &part.padding {
            put("padding", padding.clone());
        }
        put("content", content(part));
        let mut block = Value::from(out);
        // Its code shows and hides this column, not the block.
        for want in &part.around {
            if !self.used.insert(want.clone()) {
                continue;
            }
            let mut column = json!({"id": want, "type": "column"});
            if let Some(size) = block.get("size").cloned() {
                remove(&mut block, "size");
                column["size"] = size;
            }
            if let Some(inner) = part.inner {
                block["size"] = px(inner);
            }
            column["children"] = json!([block]);
            block = column;
        }
        block
    }

    fn children(&mut self, id: &str) -> Option<&mut Vec<Value>> {
        find(&mut self.root, id)?
            .get_mut("children")?
            .as_array_mut()
    }

    fn push(&mut self, id: &str, node: Value) {
        if let Some(children) = self.children(id) {
            children.push(node);
        }
    }

    fn put_first(&mut self, node: Value) {
        if let Some(Value::Array(children)) = self.root.get_mut("children") {
            children.insert(0, node);
        }
    }

    /// Before or after the child with this id, or the last one.
    fn beside(&mut self, parent: &str, node: Value, near: &str, is_before: bool) {
        if let Some(children) = self.children(parent) {
            let last = children.len().saturating_sub(1);
            let at = place_of(children, near).unwrap_or(last);
            let at = if is_before { at } else { at + 1 };
            children.insert(at.min(children.len()), node);
        }
    }

    /// Puts the mod in the place of a shipped one.
    fn swap(&mut self, id: &str, part: &Part, size: Option<f64>, low: f64, high: f64) {
        let Some(node) = find(&mut self.root, id) else {
            return;
        };
        node["content"] = content(part);
        remove(node, "hidden");
        if let Some(size) = size.filter(|px| *px != 0.0)
            && node_px(node).is_some()
        {
            node["size"] = px(size.max(low).min(high));
        }
        for (field, value) in [("min", &part.min), ("max", &part.max)] {
            if let Some(value) = value
                && node.get(field).is_some()
            {
                node[field] = value.clone();
            }
        }
    }

    /// What stands at the top of the work column.
    fn tabs(&self) -> String {
        self.tab_row.clone().unwrap_or_else(|| "tabs".to_owned())
    }

    fn add(&mut self, part: &Part) {
        let size = part.px;
        match part.at {
            "spaces" | "agents" => {
                let part = Part {
                    max: None,
                    ..part.clone()
                };
                self.swap(part.at, &part, None, 16.0, 1600.0);
            }
            "tabs" => self.swap("tabs", part, size, 24.0, 120.0),
            "side-top" => self.swap("sidebar-top", part, size, 24.0, 160.0),
            "side-foot" => self.swap("sidebar-footer", part, size, 20.0, 240.0),
            "lists" => {
                let block = self.block(part, None, false);
                if let Some(node) = find(&mut self.root, "sidebar-lists") {
                    node["children"] = json!([block]);
                }
            }
            "sidebar" => {
                let part = Part {
                    min: None,
                    max: None,
                    ..part.clone()
                };
                let block = self.block(&part, None, false);
                if let Some(node) = find(&mut self.root, "sidebar") {
                    node["children"] = json!([block]);
                    if let Some(size) = size.filter(|px| (150.0..=480.0).contains(px)) {
                        node["size"] = px(size);
                    }
                }
            }
            "files" | "changes" => {
                if let Some(node) = find(&mut self.root, part.at) {
                    node["content"] = content(part);
                }
                self.open_panel(part.at, size);
            }
            "panel" => {
                let mut block = self.block(part, None, true);
                remove(&mut block, "min");
                remove(&mut block, "max");
                let id = text(&block, "id").unwrap_or_default().to_owned();
                self.push("panel-body", block);
                self.open_panel(&id, size);
            }
            "header" => self.header(part),
            "tabs-beside" => self.beside_tabs(part, size),
            "side-extra" => self.side_extra(part, size),
            "rail" => {
                let block = self.block(part, Some(size_in(size, 56.0, 0.0, f64::MAX)), true);
                self.put_first(block);
            }
            "left" => {
                let block = self.block(part, Some(size_in(size, 268.0, 24.0, 560.0)), true);
                self.put_first(block);
            }
            "right" => self.right(part, size_in(size, 320.0, 24.0, 520.0)),
            "top-bar" => {
                let block = self.block(part, Some(size_in(size, 36.0, 16.0, 140.0)), true);
                let tabs = self.tabs();
                self.beside("work", block, &tabs, true);
            }
            "top" => {
                let block = self.block(part, Some(size_in(size, 200.0, 0.0, 420.0)), true);
                let tabs = self.tabs();
                self.beside("work", block, &tabs, false);
            }
            "bottom" => self.bottom(part, size_in(size, 28.0, 0.0, f64::MAX)),
            "watch" => {
                let block = self.block(part, Some(size.unwrap_or_default()), true);
                self.push("work", block);
            }
            "float" => self.float(part),
            "toast" => self.root["toast"] = part.of.as_str().into(),
            "menu" => self.root["terminal_menu"] = part.of.as_str().into(),
            "link" => {
                if !self.root.get("link_handlers").is_some_and(Value::is_array) {
                    self.root["link_handlers"] = json!([]);
                }
                if let Some(Value::Array(handlers)) = self.root.get_mut("link_handlers") {
                    handlers.push(part.of.as_str().into());
                }
            }
            "whole" => self.whole(part),
            _ => {}
        }
    }

    /// In the sheet, where a finger can drag its edge; only a narrow strip stands
    /// outside.
    fn right(&mut self, part: &Part, size: f64) {
        let mut block = self.block(part, Some(size), true);
        if size < 160.0 {
            self.push("work-body", block);
            return;
        }
        // That wide in a full landscape window, and a share of a narrower one: a
        // fixed width leaves the terminals of an upright iPad nothing.
        let share = size / (WORK - size);
        block["size"] = json!({"weight": (share * 1000.0).round_ties_even() / 1000.0});
        let bound = |key: &str, or: f64| block.get(key).and_then(Value::as_f64).unwrap_or(or);
        let (min, max) = (bound("min", 220.0), bound("max", 900.0));
        block["min"] = min.min(size).min(280.0).into();
        block["max"] = max.max(900.0).into();
        self.push("sheet", block);
    }

    fn header(&mut self, part: &Part) {
        let Some(main) = find(&mut self.root, "main") else {
            return;
        };
        let pane = &mut main["content"]["pane"];
        if !pane.is_object() {
            *pane = json!({});
        }
        pane["lone"] = true.into();
        pane["header"] = json!({
            "content": content(part),
            "height": part.px.filter(|px| *px != 0.0).unwrap_or(30.0),
            "position": part.position.unwrap_or("top"),
            "reveal": part.reveal.unwrap_or("always"),
        });
    }

    fn float(&mut self, part: &Part) {
        let id = self.fresh(part.id.as_deref());
        let mut float = json!({
            "id": id,
            "content": content(part),
            "edge": part.edge.unwrap_or("right"),
            "align": part.align.unwrap_or("center"),
        });
        if let Some(peek) = part.peek.filter(|px| *px != 0.0) {
            float["peek"] = peek.into();
        }
        let Some(main) = find(&mut self.root, "main") else {
            return;
        };
        if !main.get("floating").is_some_and(Value::is_array) {
            main["floating"] = json!([]);
        }
        if let Some(Value::Array(floats)) = main.get_mut("floating") {
            floats.push(float);
        }
    }

    fn whole(&mut self, part: &Part) {
        let mut root = json!({
            "id": "root", "type": "row", "title": self.root["title"], "titlebar": "none",
            "background": "background",
            "children": [{"id": "gallery", "type": "block", "content": content(part)}],
        });
        for field in ["toast", "terminal_menu", "link_handlers"] {
            if let Some(value) = self.root.get(field) {
                root[field] = value.clone();
            }
        }
        self.root = root;
    }

    fn open_panel(&mut self, child: &str, size: Option<f64>) {
        if let Some(panel) = find(&mut self.root, "panel") {
            remove(panel, "hidden");
            if let Some(size) = size.filter(|px| *px != 0.0) {
                panel["size"] = px(size.clamp(240.0, 640.0));
            }
        }
        if let Some(body) = find(&mut self.root, "panel-body") {
            body["active"] = child.into();
        }
    }

    fn beside_tabs(&mut self, part: &Part, size: Option<f64>) {
        if self.tab_row.is_none() {
            let id = self.fresh(Some("tab-row"));
            if let Some(children) = self.children("work")
                && let Some(at) = place_of(children, "tabs")
            {
                let mut tabs = children[at].take();
                let size = tabs.get("size").cloned().unwrap_or_default();
                remove(&mut tabs, "size");
                children[at] = json!({
                    "id": id, "type": "row", "size": size, "resizable": false,
                    "children": [tabs],
                });
            }
            self.tab_row = Some(id);
        }
        let row = self.tabs();
        let block = self.block(part, Some(size_in(size, 96.0, 24.0, 520.0)), true);
        if let Some(children) = self.children(&row) {
            let at = if part.first { 0 } else { children.len() };
            children.insert(at, block);
        }
    }

    /// A block of the sidebar: small ones between the lists and the foot, taller
    /// ones as a list of their own.
    fn side_extra(&mut self, part: &Part, size: Option<f64>) {
        let mut block = self.block(part, size, true);
        if size.is_none() {
            block["size"] = json!({"weight": 1});
            if block.get("min").is_none() {
                block["min"] = 60.into();
            }
        }
        let lists = self.children("sidebar-lists").map(std::mem::take);
        let lists = lists.unwrap_or_default();
        let last = lists.last().and_then(|child| text(child, "id"));
        let near = part.before.as_deref().or(part.after.as_deref());
        let near = near
            .or(Some("agents"))
            .filter(|near| place_of(&lists, near).is_some())
            .or(last)
            .unwrap_or_default()
            .to_owned();
        let is_last = last == Some(near.as_str());
        if let Some(children) = self.children("sidebar-lists") {
            *children = lists;
        }
        let has_before = part.before.is_some();
        if size.is_some_and(|px| px < 90.0) && is_last && !has_before {
            self.beside("sidebar", block, "sidebar-lists", false);
        } else {
            self.beside("sidebar-lists", block, &near, has_before);
        }
    }

    fn bottom(&mut self, part: &Part, size: f64) {
        if let Some(wide) = part.wide.filter(|px| *px != 0.0) {
            // A chip in a status row.
            if self.chips.is_none() {
                let id = self.fresh(Some("gallery-status"));
                let rest = self.fresh(Some("gallery-status-rest"));
                let row = json!({
                    "id": id, "type": "row", "size": px(size.clamp(20.0, 60.0)),
                    "resizable": false,
                    "children": [{"id": rest, "type": "block", "content": {"mod": "workspace-status"}}],
                });
                self.push("work", row);
                self.chips = Some(id);
            }
            let row = self.chips.clone().unwrap_or_default();
            let block = self.block(part, Some(wide.clamp(20.0, 900.0)), true);
            if let Some(children) = self.children(&row) {
                children.insert(children.len().saturating_sub(1), block);
            }
            return;
        }
        let mut block = self.block(part, Some(size.clamp(16.0, 460.0)), true);
        if size <= 60.0 {
            self.push("work", block);
            return;
        }
        // Below the terminals, inside the sheet: its edge can be dragged there.
        let column = self.below.clone().unwrap_or_else(|| {
            let id = self.fresh(Some("gallery-main"));
            if let Some(children) = self.children("sheet")
                && let Some(at) = place_of(children, "main")
            {
                let main = children[at].take();
                children[at] = json!({"id": id, "type": "column", "children": [main]});
            }
            id
        });
        self.below = Some(column.clone());
        if block.get("min").is_none() {
            block["min"] = size.min(60.0).into();
        }
        self.push(&column, block);
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
