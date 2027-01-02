//! Mods that draw several pieces, or wait for Herdr's panel stack to show them.

use std::collections::BTreeSet;

use super::{
    json::Dict,
    layout::{Part, Spot},
    text::{Pattern, head, literal, patterns, tail},
};

patterns! {
    HEAD = r"(?:^|\n)[ \t]*(?:export\s+)?(?:function\s+(\w+)\s*\([^)]*\)\s*\{|(?:const|let)\s+(\w+)\s*=\s*(?:\([^)]*\)|\w+)\s*=>|(?:get\s+)?(\w+)\s*\([^)]*\)\s*\{)";
    ACTIVE = r#"\.active\s*===?\s*(?:["'`]([\w-]+)["'`]|([A-Z][A-Z0-9_]*)\b)"#;
    WORKS_IT = r"\brun\(|children|\.some\(|docked|\bsvg\(|\.child\(";
    RESTS = r"\.active\s*!==?\s*([a-z]\w*)\b";
    ROLE_PROP = r"\bprops\(\)\??\.(view|part|mode|role|kind|section|block|show|which|as)\b";
    PROPS_LIST = r"\{([^{}]*)\}\s*=\s*(?:\w+\.)?props\(\)";
    ROLE_NAME = r"\b(view|part|mode|role|kind|section|block|show|which|as)\b";
}

/// Children of the panel stack that Herdr has itself.
const SHIPPED_CHILDREN: [&str; 3] = ["files", "changes", "main"];
/// What looks like the head of a function and says nothing of this kind.
const NO_ASKERS: [&str; 7] = ["if", "for", "while", "switch", "render", "init", "toggle"];

/// What constants of this name are set to.
fn constants(script: &str, name: &str) -> Vec<String> {
    let set = Pattern::new(format!(r#"\b{name}\s*=\s*["'`]([\w-]+)["'`]"#));
    let all = set.all(script);
    all.iter().map(|one| one.text(1).to_owned()).collect()
}

/// The child of Herdr's panel stack this mod has to be: it asks whether
/// `panel-body` shows it, and knows no other place.
pub fn waits_in_panel(script: &str) -> Option<String> {
    if !script.contains("panel-body") {
        return None;
    }
    for start in HEAD.all(script) {
        let name = [1, 2, 3].into_iter().find_map(|group| start.get(group));
        let name = name.unwrap_or_default();
        let body = head(&script[start.all().end..], 600);
        let body = HEAD.find(body).map_or(body, |next| &body[..next.start]);
        let Some(active) = ACTIVE.groups(body) else {
            continue;
        };
        let works_it = WORKS_IT.is_in(body) || !body.contains("panel-body");
        if NO_ASKERS.contains(&name) || works_it {
            continue;
        }
        let constant = active.get(2);
        let child = match active.get(1) {
            Some(child) => Some(child.to_owned()),
            None => constants(script, constant.unwrap_or_default())
                .into_iter()
                .next(),
        };
        let Some(child) = child.filter(|child| !SHIPPED_CHILDREN.contains(&child.as_str())) else {
            continue;
        };
        let mut named = format!(r#"["'`]{}["'`]"#, literal(&child));
        if let Some(constant) = constant {
            named.push_str(&format!(r"|\b{constant}\b"));
        }
        if Pattern::new(named).all(body).len() > 1 {
            continue;
        }
        let calls = Pattern::new(format!(r"(?<![\w.])(?:this\.)?{name}\("));
        let least = if start.get(2).is_some() { 1 } else { 2 };
        if calls.all(script).len() >= least {
            return Some(child);
        }
    }
    // A function many panels share: it is told the id of the one that asks, and
    // says that this one rests while another shows.
    for rests in RESTS.all(script) {
        if !tail(&script[..rests.all().start], 700).contains("panel-body") {
            continue;
        }
        let given = literal(rests.text(1));
        let named = Pattern::new(format!(r#"\b{given}\s*:\s*["'`]([\w-]+)["'`]"#));
        let by_constant = Pattern::new(format!(r"\b{given}\s*:\s*([A-Z][A-Z0-9_]*)\b"));
        let named = named.all(script);
        let mut ids: BTreeSet<String> = named.iter().map(|one| one.text(1).to_owned()).collect();
        for constant in by_constant.all(script) {
            ids.extend(constants(script, constant.text(1)));
        }
        let is_shipped = |id: &String| SHIPPED_CHILDREN.contains(&id.as_str());
        if ids.len() == 1 && !ids.iter().any(is_shipped) {
            return ids.pop_first();
        }
    }
    None
}

fn props_of(key: &str, value: &str) -> Dict {
    let mut props = Dict::new();
    props.insert(key.to_owned(), value.into());
    props
}

/// The props that ask a mod with several views for the one of this spot:
/// `{ mode: "sidebar" }` in the documents, and read by the code.
pub fn role_props(docs: &str, script: &str, at: Spot) -> Option<Dict> {
    let words = match at {
        "side-extra" => "sidebar|side",
        "right" => "panel|sidebar|side",
        "bottom" => "status|statusbar|footer|bar",
        "tabs-beside" => "button|toggle",
        _ => return None,
    };
    let asked = Pattern::new(format!(
        r#"\{{\s*["']?(\w+)["']?\s*:\s*["']({words})["']\s*\}}"#
    ));
    asked.all(docs).iter().find_map(|asked| {
        let (key, value) = (asked.text(1), asked.text(2));
        let is_read = Pattern::new(format!(
            r#"\b{key}\b[^\n]{{0,40}}={{2,3}}\s*["']{value}["']|props\(\)\??\.{key}\b"#
        ));
        is_read.is_in(script).then(|| props_of(key, value))
    })
}

/// The other blocks of a mod that draws several pieces of the sidebar and shows the
/// spaces without a prop: `PARTS[props()?.view] ?? Spaces` or `view === "agents"`,
/// and the documents speak of that block.
pub fn companions(docs: &str, script: &str) -> Vec<Part> {
    let direct = ROLE_PROP.all(script);
    let mut keys: BTreeSet<&str> = direct.iter().map(|one| one.text(1)).collect();
    let lists = PROPS_LIST.all(script);
    let lists: Vec<&str> = lists.iter().map(|one| one.text(1)).collect();
    for list in lists {
        keys.extend(ROLE_NAME.all(list).iter().map(|one| one.text(1)));
    }
    for key in keys {
        let has_table = Pattern::new(format!(r"\[\s*(?:props\(\)\??\.)?{key}\s*\]")).is_in(script);
        let knows = |word: &str| {
            let is_dialog = Pattern::any_case(&format!(
                r#"(?:openOverlay|popup|dialog)\w*\([^)\n]{{0,60}}["'`]{word}["'`]|openOverlay\([^;]{{0,200}}\b{key}\s*:\s*["'`]{word}["'`]"#
            ));
            let compares = Pattern::new(format!(r#"\b{key}\b\s*={{2,3}}\s*["']{word}["']"#));
            let lists = Pattern::new(format!(
                r#"\{{[^{{}}]{{0,400}}?[{{,\s]["']?{word}["']?\s*:\s*[A-Z]\w*\s*[,}}]"#
            ));
            !is_dialog.is_in(script) && (compares.is_in(script) || has_table && lists.is_in(script))
        };
        let is_told = |word: &str| {
            Pattern::new(format!(r#"[`"']{word}[`"']"#)).is_in(docs)
                && Pattern::new(format!(r"\b{key}\b")).is_in(docs)
        };
        if !(knows("agents") && is_told("agents")) {
            continue;
        }
        let mut out = vec![Part {
            props: Some(props_of(key, "agents")),
            ..Part::at("agents")
        }];
        let mut feet = ["footer", "foot"].into_iter();
        if let Some(foot) = feet.find(|foot| knows(foot) && is_told(foot)) {
            out.push(Part {
                props: Some(props_of(key, foot)),
                ..Part::sized("side-foot", 38.0)
            });
        }
        return out;
    }
    Vec::new()
}
