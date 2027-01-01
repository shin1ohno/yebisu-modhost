//! Reading layout trees: nodes, blocks, and one copy of a mod in one spot.

use std::sync::LazyLock;

use serde_json::{Value, json};

use super::{
    json::{Dict, is_true, list, number, text},
    text::patterns,
};

/// A spot of the window; `window.rs` puts mods into them.
///
/// `tabs spaces agents lists sidebar side-top side-foot files changes header`
/// take the place of the shipped piece. `tabs-beside side-extra rail panel right
/// left top-bar top bottom float` are added beside it (`top` is under the tab
/// bar). `toast menu link` are fields of the layout's root. `watch` is a block
/// without size that only runs, `whole` the whole window.
pub type Spot = &'static str;

pub const SWAPS: [Spot; 10] = [
    "tabs",
    "spaces",
    "agents",
    "lists",
    "sidebar",
    "side-top",
    "side-foot",
    "files",
    "changes",
    "header",
];
pub const ROOTS: [Spot; 3] = ["toast", "menu", "link"];
pub const SIDES: [Spot; 4] = ["left", "right", "top", "bottom"];

/// Folders that hold nothing of an entry.
pub const SKIP: [&str; 4] = [".git", "node_modules", ".DS_Store", ".done"];

/// One copy per window; the others can stand side by side.
pub fn is_single(spot: Spot) -> bool {
    SWAPS.contains(&spot) || ["toast", "menu", "whole"].contains(&spot)
}

pub fn is_swap(spot: Spot) -> bool {
    SWAPS.contains(&spot)
}

pub fn is_root(spot: Spot) -> bool {
    ROOTS.contains(&spot)
}

patterns! {
    BLOCK_ID = r"\A(?:[A-Za-z0-9_.:-]{1,60})\z";
}

/// One copy of a mod in one spot of the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub at: Spot,
    /// Which mod, once that is settled.
    pub of: String,
    pub props: Option<Dict>,
    pub id: Option<String>,
    pub px: Option<f64>,
    pub min: Option<Value>,
    pub max: Option<Value>,
    pub padding: Option<Value>,
    pub window_drag: bool,
    pub hidden: bool,
    /// Its width where `px` is the height of the row it stands in.
    pub wide: Option<f64>,
    /// Its height where it is the small head of a column of its own, whose width is
    /// `px`.
    pub inner: Option<f64>,
    pub before: Option<String>,
    pub after: Option<String>,
    pub first: bool,
    pub position: Option<&'static str>,
    pub reveal: Option<&'static str>,
    pub edge: Option<&'static str>,
    pub align: Option<&'static str>,
    pub peek: Option<f64>,
    /// Ids of the columns around it, which its code may ask for.
    pub around: Vec<String>,
    /// A block of the documents without a word on where it goes.
    pub is_weak: bool,
    /// Its code works only while the panel stack shows it.
    pub waits: bool,
}

impl Part {
    pub fn at(at: Spot) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }

    pub fn sized(at: Spot, px: impl Into<Option<f64>>) -> Self {
        Self {
            at,
            px: px.into(),
            ..Self::default()
        }
    }

    pub fn with(self, at: Spot, px: impl Into<Option<f64>>) -> Self {
        Self {
            at,
            px: px.into(),
            ..self
        }
    }

    /// Its size, or Herdr's own for a panel.
    fn width(&self) -> f64 {
        self.px.filter(|px| *px != 0.0).unwrap_or(320.0)
    }

    pub fn is_large(&self) -> bool {
        ["panel", "files", "changes"].contains(&self.at)
            || ["right", "left", "top", "bottom"].contains(&self.at)
                && self.wide.is_none_or(|wide| wide == 0.0)
                && self.width() > 130.0
    }

    pub fn to_json(&self) -> Value {
        let mut out = Dict::new();
        let mut put = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                out.insert(key.to_owned(), value);
            }
        };
        let words = |text: &Option<String>| text.clone().map(Value::from);
        put("at", Some(self.at.into()));
        put("props", self.props.clone().map(Value::from));
        put("id", words(&self.id));
        put("px", self.px.map(Value::from));
        put("min", self.min.clone());
        put("max", self.max.clone());
        put("padding", self.padding.clone());
        put("window_drag", self.window_drag.then_some(true.into()));
        put("hidden", self.hidden.then_some(true.into()));
        put("wide", self.wide.map(Value::from));
        put("inner", self.inner.map(Value::from));
        put("before", words(&self.before));
        put("after", words(&self.after));
        put("first", self.first.then_some(true.into()));
        put("position", self.position.map(Value::from));
        put("reveal", self.reveal.map(Value::from));
        put("edge", self.edge.map(Value::from));
        put("align", self.align.map(Value::from));
        put("peek", self.peek.map(Value::from));
        put(
            "around",
            (!self.around.is_empty()).then(|| json!(self.around)),
        );
        put(
            "mod",
            (!self.of.is_empty()).then(|| Value::from(self.of.as_str())),
        );
        Value::from(out)
    }
}

pub fn is_node(value: &Value) -> bool {
    value.is_object()
        && text(value, "type")
            .is_some_and(|kind| ["block", "row", "column", "stack"].contains(&kind))
}

static NOTHING: LazyLock<Value> = LazyLock::new(|| Value::Null);

/// What a node shows; `null` if it shows nothing.
pub fn content(node: &Value) -> &Value {
    node.get("content")
        .filter(|content| content.is_object())
        .unwrap_or(&NOTHING)
}

/// The mod a node shows.
pub fn shown_mod(node: &Value) -> Option<&str> {
    text(content(node), "mod")
}

/// The props a node hands its mod.
pub fn props(node: &Value) -> Option<&Dict> {
    content(node).get("props")?.as_object()
}

pub fn node_px(node: &Value) -> Option<f64> {
    number(node.get("size")?.get("px"), 0.0, 1600.0)
}

/// The mods a layout, or any part of one, names; with repeats, in order.
pub fn refs(value: &Value) -> Vec<&str> {
    let mut out = Vec::new();
    collect_refs(value, &mut out);
    out
}

fn collect_refs<'v>(value: &'v Value, out: &mut Vec<&'v str>) {
    match value {
        Value::Object(dict) => {
            let is_node = is_true(dict.get("type"));
            for (key, value) in dict {
                match (key.as_str(), value) {
                    ("mod", Value::String(name)) => out.push(name),
                    ("toast" | "terminal_menu", Value::String(name)) if is_node => out.push(name),
                    ("link_handlers", Value::Array(names)) if is_node => {
                        out.extend(names.iter().filter_map(Value::as_str));
                    }
                    (_, value) => collect_refs(value, out),
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|value| collect_refs(value, out)),
        _ => {}
    }
}

/// A step on the way down to a node: the node above, and the place of its child
/// that leads on. The last step is the node itself.
#[derive(Clone, Copy)]
pub struct Step<'v> {
    pub node: &'v Value,
    pub child: Option<usize>,
}

/// A node with all the steps down to it, its own included.
pub type Way<'v> = Vec<Step<'v>>;

pub fn walk(root: &Value) -> Vec<Way<'_>> {
    fn go<'v>(node: &'v Value, above: &[Step<'v>], out: &mut Vec<Way<'v>>) {
        let mut way = above.to_vec();
        way.push(Step { node, child: None });
        out.push(way);
        for (at, child) in list(node, "children").iter().enumerate() {
            if child.is_object() {
                let mut above = above.to_vec();
                above.push(Step {
                    node,
                    child: Some(at),
                });
                go(child, &above, out);
            }
        }
    }
    let mut out = Vec::new();
    go(root, &[], &mut out);
    out
}

/// The nodes that show something.
pub fn leaves(root: &Value) -> Vec<&Value> {
    walk(root)
        .into_iter()
        .filter_map(|way| way.last().map(|step| step.node))
        .filter(|node| is_true(Some(content(node))))
        .collect()
}

pub fn is_block_id(id: &str) -> bool {
    BLOCK_ID.is_in(id)
}

/// The fields of a block that are safe to carry over.
pub fn keep(node: &Value) -> Part {
    let bound = |key: &str| {
        let value = node.get(key)?;
        number(Some(value), 0.0, 1600.0).map(|_| value.clone())
    };
    Part {
        props: props(node).filter(|props| !props.is_empty()).cloned(),
        id: text(node, "id")
            .filter(|id| is_block_id(id))
            .map(str::to_owned),
        min: bound("min"),
        max: bound("max"),
        window_drag: node.get("window_drag") == Some(&Value::Bool(true)),
        hidden: node.get("hidden") == Some(&Value::Bool(true)),
        padding: node
            .get("padding")
            .filter(|value| value.as_f64().is_some_and(|px| (0.0..=40.0).contains(&px)))
            .cloned(),
        ..Part::default()
    }
}

/// One of these words, if the field has one.
fn word(node: &Value, key: &str, words: &[&'static str]) -> Option<&'static str> {
    let text = text(node, key)?;
    words.iter().copied().find(|word| *word == text)
}

pub fn header_part(node: &Value) -> Part {
    let hover = text(node, "reveal") == Some("hover");
    let most = if hover { 10_000.0 } else { 200.0 };
    Part {
        px: Some(number(node.get("height"), 16.0, most).unwrap_or(30.0)),
        position: Some(word(node, "position", &["top", "bottom"]).unwrap_or("top")),
        reveal: Some(if hover { "hover" } else { "always" }),
        props: keep(node).props,
        ..Part::at("header")
    }
}

pub fn float_part(node: &Value) -> Part {
    let Part { props, id, .. } = keep(node);
    Part {
        edge: Some(word(node, "edge", &SIDES).unwrap_or("right")),
        align: Some(word(node, "align", &["start", "center", "end"]).unwrap_or("center")),
        peek: number(node.get("peek"), 8.0, 400.0),
        props,
        id,
        ..Part::at("float")
    }
}

/// The same block described twice is one block, and a mod gets one large place:
/// the rest of its pages are a tap away in it.
pub fn tidy(mut parts: Vec<Part>) -> Vec<Part> {
    parts.sort_by_key(|part| match part.at {
        at if is_swap(at) || is_root(at) => 0,
        "right" => 2,
        _ => 1,
    });
    let mut out: Vec<Part> = Vec::new();
    for part in parts {
        let at = part.at;
        let is_there = |spot: &str| out.iter().any(|other| other.at == spot);
        let same = |other: &Part| {
            !is_root(other.at)
                && (other.props == part.props && other.at != "header"
                    || part.id.is_some() && other.id == part.id)
        };
        // One `watch` is enough; a second one would do the work twice.
        let is_double = (is_single(at) || at == "watch") && is_there(at)
            || !is_root(at) && !is_swap(at) && out.iter().any(same)
            || part.is_large() && out.iter().any(Part::is_large);
        if !is_double {
            out.push(part);
        }
    }
    // Beside other blocks a tiny panel is the small head of one.
    let is_head = |part: &Part| {
        ["right", "panel"].contains(&part.at) && 2.0 < part.width() && part.width() <= 60.0
    };
    if out.iter().all(is_head) {
        return out;
    }
    out.retain(|part| !is_head(part));
    out
}
