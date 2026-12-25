//! A layout without the blocks that show a mod nobody has, and without option
//! patches for them.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{
    json::{Dict, is_true, list, text},
    layout::shown_mod,
};

pub fn prune(layout: &Value, gone: &BTreeSet<String>) -> Value {
    let mut layout = layout.clone();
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
