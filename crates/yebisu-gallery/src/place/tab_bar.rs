//! Herdr's tab bar with a button for each panel an entry puts into the panel
//! stack.
//!
//! The shipped bar knows Files and Changes only: it draws no button for another
//! panel and closes it when the space changes. The recipes of such entries ask the
//! owner to change a copy of the bar; this makes that change on the bar of the
//! installed Herdr. Where a line it changes is not found, as in another Herdr, no
//! bar is made, and the panel opens by command.

use std::path::Path;

use serde_json::{Value, json};

use super::{
    files::names,
    json::{self, Dict, list, text},
    layout::{content, shown_mod},
    text::{Pattern, literal, patterns},
};

patterns! {
    ENABLED = r#"const enabled = (shared\("workspace\.panels"\) \?\? \[[^\]\n]*\]);"#;
    CHANGES = r#"\n([ \t]*)\.when\([^\n]*enabled\.includes\("changes"\)[^\n]*panelButton\("changes"[^\n]*\)\)\)"#;
    IMPORTS = r"(?m)^import [^\n]*;$|^\} from [^\n]*;$";
}

/// What a button takes from the tabs, where the bar counts it.
const WIDTHS: [(&str, usize); 2] = [("const panelWidths = ", 78), ("const iconWidths = ", 32)];

/// A child of the panel stack.
pub struct Panel {
    pub id: String,
    pub label: String,
    pub icon: String,
    /// Not if the entry has a button for it already.
    pub has_button: bool,
}

/// The code of the bar with the panels in.
pub fn bar(code: &str, panels: &[Panel]) -> Option<String> {
    if ENABLED.all(code).len() != 1 || CHANGES.all(code).len() != 1 {
        return None;
    }
    let code = ENABLED.replace(code, |groups| {
        let shipped = groups.text(1);
        format!("const enabled = [...({shipped}), ...PANELS.map(p => p.id)];")
    });
    let mut code = CHANGES.replace(&code, |groups| {
        let (all, pad) = (groups.text(0), groups.text(1));
        format!(
            "{all}\n{pad}.children(panelIcons ? PANELS.filter(p => p.button).map(p => panelButton(p.id, p.label, p.icon)) : [])"
        )
    });
    let shown = panels.iter().filter(|panel| panel.has_button).count();
    for (start, width) in WIDTHS {
        let line = Pattern::new(format!(r"({}[^\n;]+);", literal(start)));
        if let Some(groups) = line.groups(&code) {
            let (place, new) = (
                groups.all(),
                format!("{} + {};", groups.text(1), shown * width),
            );
            code.replace_range(place, &new);
        }
    }
    let imports = IMPORTS.all(&code);
    let last = imports.last().map_or(0, |line| line.all().end);
    let rows: Value = panels
        .iter()
        .map(|panel| {
            json!({"id": panel.id, "label": panel.label, "icon": panel.icon,
                "button": panel.has_button})
        })
        .collect();
    let rows = json::line(&rows);
    Some(format!(
        "{}\n\n// Panels of gallery entries in the stack beside Files and Changes.\nconst PANELS = {rows};{}",
        &code[..last],
        &code[last..]
    ))
}

/// A drawing of the mod's own for its button; `to` is its name in the app.
pub fn icon(folder: &Path, name: &str, to: &str, child: &str) -> String {
    let mut here = names(folder);
    here.retain(|file| file.ends_with(".svg"));
    let wanted = [
        &format!("{name}.svg"),
        &format!("{child}.svg"),
        "icon.svg",
        "panel.svg",
        "logo.svg",
    ];
    let named = wanted
        .into_iter()
        .find(|want| here.iter().any(|file| file == want));
    match named.or(here.first().filter(|_| here.len() == 1).map(String::as_str)) {
        Some(file) => format!("mods/{to}/{file}"),
        None => "mods/files/file.svg".to_owned(),
    }
}

fn find<'v>(node: &'v Value, id: &str) -> Option<&'v Value> {
    if text(node, "id") == Some(id) {
        return Some(node);
    }
    list(node, "children")
        .iter()
        .find_map(|child| find(child, id))
}

/// The children of the panel stack that are not Herdr's own, with their mods.
pub fn panels(layout: &Value) -> Vec<(String, String)> {
    let stack = find(layout, "panel-body").map_or(&[][..], |stack| list(stack, "children"));
    let children = stack.iter().filter_map(|child| {
        let id = text(child, "id")?;
        let of = shown_mod(child)?;
        (!["files", "changes"].contains(&id)).then(|| (id.to_owned(), of.to_owned()))
    });
    children.collect()
}

/// Lets the block of the tab bar show something else.
pub fn set_tabs(layout: &mut Value, tabs: Dict) {
    if text(layout, "id") == Some("tabs") {
        layout["content"] = tabs.into();
    } else if let Some(Value::Array(children)) = layout.get_mut("children") {
        for child in children {
            set_tabs(child, tabs.clone());
        }
    }
}

/// What the block of the tab bar shows.
pub fn tabs(layout: &Value) -> Option<&Dict> {
    content(find(layout, "tabs")?).as_object()
}

#[cfg(test)]
#[path = "tab_bar_tests.rs"]
mod tests;
