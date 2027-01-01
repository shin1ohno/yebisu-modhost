//! What an entry's documents show and say: layout snippets, and sentences that
//! put a mod somewhere.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use serde_json::Value;

use super::{
    code::has_empty_view,
    json::{self, Dict, is_true},
    layout::{
        Part, Spot, content, float_part, header_part, is_node, is_swap, keep, leaves, node_px,
        refs, shown_mod, tidy,
    },
    names::{by_id, by_name},
    shown::tree_parts,
    text::{Pattern, Seen, head, length, literal, patterns, strip, tail},
    words::{Place, plain, spot},
};

/// Words that put one thing in the place of another.
const MOD_VERB: &str = "replac|instead of|in place of|takes? the place|swap|becomes?|chang(?:e|ed|ing)\\b|point|→|->|=>|substitut|sustituy|reemplaz|замен|вместо|替换|代替|取代|改成|改为|换成|替換|置き換|差し替え|代わり|교체|대신|바꾸|ersetz|statt|remplac|au lieu";

/// A shipped mod the documents may name, and the piece it is.
const SHIPPED: [(&str, Spot); 11] = [
    ("sheet-tabs", "tabs"),
    ("tabs", "tabs"),
    ("terminals-bar", "tabs"),
    ("spaces", "spaces"),
    ("agents", "agents"),
    ("sheet-pane", "header"),
    ("pane", "header"),
    ("files", "files"),
    ("changes", "changes"),
    ("workspace-status", "status"),
    ("sheet-side", "sidebar"),
];

patterns! {
    FENCED = r"(?s)```.*?```";
    BLOCK = r"(?s)```[^\n]*\n(.*?)```";
    COMMENT = r"(?m)^\s*//.*$";
    TRAILING = r",(\s*[}\]])";
    LONE_OBJECT = r#"\{\s*""#;
    VALUE = r"[{\[]";
    ITEM = r"\A(?:([-*+|#>]|\d+[.)])\s?)";
    SENTENCES = r"\n|(?<=[.!?。])\s(?=[A-Z`*\u{3000}-\u{ffff}])";
    ASIDE = r#"(?i)\bbutton\b|panelButton|workspace\.panels|\[\s*["']files["']"#;
    NOTHING_SHOWN = r"\b(draws|shows|renders) nothing\b(?! (until|when|while|if|unless))|\bnothing to see\b|\bno (visible )?(ui|interface|region) of its own\b";
    IS_DOWN = r"direction\W{1,6}down|:down";
    TAB_NAME = r#"\bname\W{1,6}([\w .-]{1,40}?)(?:\s+--|\s*["'`,}\n]|$)"#;
    STATUS_ROW = r"status ?-?(bar|row|line)";
    STATUS_ROW_HERE = r"status ?-?(row|bar|line)|状态栏";
    STATUS_OR_BAR = r"status|bar\b";
    BUTTON_ROLE = r"(toggle|button|btn)$";
    SIDEBAR = r"side ?bar";
    LAST_OR_RIGHT = r"last child|right";
    AT_THE_TOP = r"top[- ]?bar|title ?bar|header|top of";
    RIGHT_COLUMN = r"right[- ](hand )?(side )?(side ?bar|panel|column|dock)";
    ELSEWHERE = r"(?i)\A(?:(?:\w+[-_])?(?:header|foot|footer|button|toggle|keys|status|statusbar|worker|toast|badge|popup|dialog)(?:[-_]\w+)?)\z";
}

static VERB: LazyLock<Pattern> = LazyLock::new(|| {
    let words = r"\bset\b|\bswitch|\buses?\b|\bmust\b|\bshould\b|\breferences?\b|\brout";
    Pattern::any_case(&format!("{MOD_VERB}|{words}"))
});

static BOTH: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(format!(
        r"(?:one|single|combined|merged) (?:side ?bar )?(?:list|tree|panel)[^.]{{0,60}}(?:{MOD_VERB})[^.]{{0,40}}\bspaces\b.{{0,16}}\bagents\b|(?:replaces|instead of|in place of|takes the place of)[^.]{{0,40}}\b(?:spaces\b.{{0,16}}\bagents|agents\b.{{0,16}}\bspaces)\b[^.]{{0,12}}\b(?:lists|panels|blocks|sections|sidebar)"
    ))
});

/// JSON in Markdown with the place it is at: fenced code first, then the running
/// text. Comments and trailing commas are allowed.
pub fn json_in(docs: &str) -> Vec<(usize, Value)> {
    let mut out = Vec::new();
    for groups in BLOCK.all(docs) {
        let code = COMMENT.replace(groups.text(1), |_| String::new());
        let start = groups.all().start;
        let found = values_in(&code, &VALUE);
        out.extend(found.into_iter().map(|(_, value)| (start, value)));
    }
    let rest = FENCED.replace(docs, |groups| " ".repeat(groups.all().len()));
    out.extend(values_in(&rest, &LONE_OBJECT));
    out
}

fn values_in(text: &str, start: &Pattern) -> Vec<(usize, Value)> {
    let text = TRAILING.replace(text, |groups| format!(" {}", groups.text(1)));
    let mut out = Vec::new();
    let mut at = 0;
    let seen = Seen::new(&text);
    while let Some(found) = start.find_from(&seen, at) {
        match json::read_at(&text, found.start) {
            Some((value, end)) => {
                out.push((found.start, value));
                at = end;
            }
            None => at = found.start + 1,
        }
    }
    out
}

/// Markdown with each paragraph and list item on one line, so that a line break
/// never cuts a sentence.
pub fn flow(docs: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    for line in docs.split('\n') {
        let line = strip(line);
        if line.starts_with("```") {
            in_code = !in_code;
            out.push(line.to_owned());
            continue;
        }
        let starts_anew = in_code || line.is_empty() || ITEM.is_in(line);
        match out.last_mut() {
            Some(last)
                if !starts_anew
                    && !last.is_empty()
                    && !["```", "#", "|"].iter().any(|mark| last.starts_with(mark)) =>
            {
                last.push(' ');
                last.push_str(line);
            }
            _ => out.push(line.to_owned()),
        }
    }
    out.join("\n")
}

/// What a sentence says about the mod, which stands in it as U+0001.
struct Replaces {
    of: Vec<(Spot, Pattern, Pattern)>,
    blocks: Vec<(Spot, Pattern)>,
    menu: Pattern,
}

static REPLACES: LazyLock<Replaces> = LazyLock::new(|| {
    // The same clause.
    let on = r"(?:(?!\b(?:and|then|und|y|e)\b|[;。])[^\n]){0,50}";
    let of = SHIPPED.into_iter().map(|(old, spot)| {
        let old = literal(old);
        let quoted = format!("[`\"'“]{old}[`\"'”]");
        // Of sed, or old and new content side by side.
        let tight = format!(
            "(?:(?<![A-Za-z])s/|mod[`\"']?\\s*:\\s*\\\\?[`\"']){old}\\\\?[`\"'/][^\\n]{{0,60}}\u{1}"
        );
        let loose = format!(
            "(?:{MOD_VERB})[^\\n]{{0,90}}{quoted}{on}\u{1}|\u{1}{on}(?:{MOD_VERB}){on}{quoted}|{quoted}[^\\n]{{0,40}}(?:{MOD_VERB}){on}\u{1}"
        );
        (spot, Pattern::new(tight), Pattern::any_case(&loose))
    });
    let pieces: [Spot; 6] = ["tabs", "spaces", "agents", "files", "changes", "status"];
    let blocks = pieces.into_iter().map(|spot| {
        let pattern = format!(
            "[`\"']?\\b{spot}\\b[`\"']?\\s+(?:block|bar|panel|list)(?:(?!, )[^\\n]){{0,60}}(?:{MOD_VERB}|name|use|reference|show|at|to|with)\\b(?:(?!\\b(?:and|then)\\b|[;。])[^\\n]){{0,30}}\u{1}"
        );
        (spot, Pattern::any_case(&pattern))
    });
    Replaces {
        of: of.collect(),
        blocks: blocks.collect(),
        menu: Pattern::any_case(
            "(?:right-click|terminal|context) menu\\s+(?:becomes|is now|→|to|with)\\s+[`\"']?\\s*\u{1}",
        ),
    }
});

/// The name, not inside a longer one.
pub fn whole_name(name: &str) -> Pattern {
    Pattern::new(format!(r"(?<![\w-]){}(?![\w-])", literal(name)))
}

/// The piece a sentence, or a line of a script, puts this mod in the place of:
/// `"mod": "agents"` becomes `"mod": "agents-waiting"`.
pub fn says_replaces(docs: &str, name: &str) -> Option<Spot> {
    let own = by_name(name, None);
    let may_be_lists = matches!(own, Some("spaces" | "agents" | "sidebar") | None);
    if may_be_lists && BOTH.is_in(&plain(head(docs, 2500)).to_lowercase()) {
        return Some("lists");
    }
    let me = whole_name(name);
    let mut got: BTreeMap<Spot, u32> = BTreeMap::new();
    for sentence in SENTENCES.split(&flow(docs)) {
        if length(sentence) > 900 || !me.is_in(sentence) {
            continue;
        }
        let said = me.replace(sentence, |_| " \u{1} ".to_owned());
        // That puts something beside it.
        let is_aside = ASIDE.is_in(sentence);
        for (spot, tight, loose) in &REPLACES.of {
            if tight.is_in(&said) {
                *got.entry(spot).or_default() += 3;
            } else if !is_aside && loose.is_in(&said) {
                *got.entry(spot).or_default() += 2;
            }
        }
        if is_aside || !VERB.is_in(&said) {
            continue;
        }
        // "Point the existing `changes` block at `git-panel`".
        for (spot, pattern) in &REPLACES.blocks {
            if pattern.is_in(&said) {
                *got.entry(spot).or_default() += 2;
            }
        }
        if REPLACES.menu.is_in(&said) {
            *got.entry("menu").or_default() += 2;
        }
    }
    let score = |spot: &str| got.get(spot).copied();
    let (at, most) = got
        .iter()
        .max_by_key(|(spot, score)| (**score, **spot))
        .map(|(spot, score)| (*spot, *score))?;
    let talks_about_both = score("spaces") == Some(most) && score("agents") == Some(most);
    if talks_about_both && score("sidebar").is_none() {
        // Leave it to better evidence.
        return None;
    }
    // One loose sentence against its own name.
    if most < 3 && own.is_some_and(|own| own != at) {
        return None;
    }
    Some(at)
}

/// The props the documents give the mod where they name it as a block's
/// content: `{ "mod": "x", "props": {...} }`. Not those of a block without size or
/// of a floating one, not those a copy in another spot has (`others`), and not
/// those that name another role than that of its own spot `at`: a worker's props
/// blank the view.
pub fn doc_props(docs: &str, name: &str, others: &[Dict], at: Option<Spot>) -> Option<Dict> {
    json_in(docs).into_iter().find_map(|(_, value)| {
        let has_no_size = node_px(&value).is_some_and(|px| px != 0.0 && px <= 2.0);
        if has_no_size || value.get("edge").is_some() {
            return None;
        }
        let shown = if json::text(&value, "mod") == Some(name) {
            &value
        } else {
            content(&value)
        };
        if json::text(shown, "mod") != Some(name) {
            return None;
        }
        let props = shown.get("props")?.as_object()?;
        let is_call = ["overlay", "target", "file"]
            .iter()
            .any(|key| props.contains_key(*key));
        let mut texts = props.values().filter_map(Value::as_str);
        let is_elsewhere =
            !matches!(at, Some("status" | "header")) && texts.any(|text| ELSEWHERE.is_in(text));
        (!is_call && !is_elsewhere && !others.contains(props)).then(|| props.clone())
    })
}

/// The documents or the code add it to the panels beside Files and Changes.
pub fn in_panel_stack(text: &str, name: &str) -> bool {
    let name = literal(name);
    Pattern::new(format!(
        r#"workspace\.panels[^\n]{{0,120}}["'`]{name}["'`]|panelButton\(\s*["'`]{name}["'`]"#
    ))
    .is_in(text)
}

/// A command that opens the mod as a pane or a tab of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub command: &'static str,
    pub args: Dict,
}

impl Pane {
    pub fn is_down(&self) -> bool {
        self.args.get("direction").and_then(Value::as_str) == Some("down")
    }
}

pub fn as_pane(docs: &str, name: &str) -> Option<Pane> {
    let me = Pattern::new(format!(
        r#"\bmod\\?["'`]?\s*[:=]?\s*\\?["'`]?{}(?![\w-])"#,
        literal(name)
    ));
    for command in ["pane.split", "tab.new"] {
        for (at, _) in docs.match_indices(command) {
            let near = head(&docs[at..], 260);
            let near = near.split("\n\n").next().unwrap_or_default();
            if !me.is_in(near) {
                continue;
            }
            let mut args = Dict::new();
            args.insert("mod".to_owned(), name.into());
            if command == "pane.split" {
                let to = if IS_DOWN.is_in(near) { "down" } else { "right" };
                args.insert("direction".to_owned(), to.into());
            } else if let Some(groups) = TAB_NAME.groups(near) {
                let title = strip(groups.text(1));
                let title = if title.is_empty() { name } else { title };
                args.insert("name".to_owned(), title.into());
            }
            return Some(Pane { command, args });
        }
    }
    None
}

/// A mod that only works in the background: its view is empty.
pub fn draws_nothing(script: &str, docs: &str) -> bool {
    has_empty_view(script)
        .unwrap_or_else(|| NOTHING_SHOWN.is_in(&plain(head(docs, 3000)).to_lowercase()))
}

/// The documents or an install script put the mod in a root field of the layout.
pub fn root_field(docs: &str, name: &str) -> Option<Spot> {
    let name = literal(name);
    let toast = format!(
        r#"["'`]?\btoast\b["'`]?\s*(?::|=|to|field to|の値を|设为|设置为)\s*\\?["'`]+(?:toast["'`]?\s*:\s*["'`])?{name}\\?["'`]"#
    );
    let menu = format!(
        r#"["'`]?\bterminal_menu\b["'`]?\s*(?::|=|to|field to|设为|设置为)\s*\\?["'`]+(?:terminal_menu["'`]?\s*:\s*["'`])?{name}\\?["'`]"#
    );
    if Pattern::new(toast).is_in(docs) {
        return Some("toast");
    }
    Pattern::new(menu).is_in(docs).then_some("menu")
}

/// Layout snippets in the documents, as parts for each mod.
pub struct Snippets<'a> {
    docs: &'a str,
    /// The documents in small letters, a paragraph a line.
    flat: String,
    names: &'a BTreeSet<String>,
    pieces: &'a BTreeMap<String, Option<Spot>>,
    /// The width each mod.json asks for.
    sizes: &'a BTreeMap<String, Option<f64>>,
    found: BTreeMap<String, Vec<Part>>,
}

pub fn from_docs(
    docs: &str,
    names: &BTreeSet<String>,
    pieces: &BTreeMap<String, Option<Spot>>,
    sizes: &BTreeMap<String, Option<f64>>,
) -> BTreeMap<String, Vec<Part>> {
    let mut snippets = Snippets {
        docs,
        flat: flow(docs).to_lowercase(),
        names,
        pieces,
        sizes,
        found: BTreeMap::new(),
    };
    for (at, value) in json_in(docs) {
        let before = FENCED.replace(tail(&docs[..at], 420), |_| " ".to_owned());
        let mut context = match before.rfind("```") {
            Some(fence) => before[fence + 1..].to_owned(),
            None => before,
        };
        if !docs[at..].starts_with("```") {
            let after = head(&docs[at..], 40);
            context.push(' ');
            context.push_str(after.split("```").next().unwrap_or_default());
        }
        snippets.take(&value, "", &context);
    }
    let found = snippets.found.into_iter();
    found
        .filter(|(_, parts)| !parts.is_empty())
        .map(|(name, parts)| (name, tidy(parts)))
        .collect()
}

impl Snippets<'_> {
    fn add(&mut self, name: &str, part: Part) {
        self.found.entry(name.to_owned()).or_default().push(part);
    }

    fn known<'v>(&self, name: Option<&'v str>) -> Option<&'v str> {
        name.filter(|name| self.names.contains(*name))
    }

    fn piece(&self, name: &str) -> Option<Spot> {
        self.pieces.get(name).copied().flatten()
    }

    fn take(&mut self, value: &Value, key: &str, context: &str) {
        let dict = match value {
            Value::Array(values) => {
                for value in values {
                    self.take(value, key, context);
                }
                return;
            }
            Value::Object(dict) => dict,
            _ => return,
        };
        let is_box = is_node(value) && json::text(value, "type") != Some("block");
        if is_box && is_true(dict.get("children")) {
            self.take_box(value, context);
            return;
        }
        if let Some(name) = self.known(shown_mod(value)) {
            let is_tab_list = content(value).pointer("/props/stack").is_some();
            if is_tab_list {
                return;
            }
            let has = |key: &str| dict.contains_key(key);
            let part = if key == "header" || has("height") && !has("size") {
                header_part(value)
            } else if key == "floating" || has("edge") && !has("type") {
                float_part(value)
            } else {
                self.lone(value, node_px(value), name, context)
            };
            self.add(name, part);
            return;
        }
        if key == "header"
            && let Some(name) = self.known(json::text(value, "mod"))
        {
            let part = Part {
                px: Some(30.0),
                position: Some("top"),
                reveal: Some("always"),
                ..Part::at("header")
            };
            self.add(name, part);
        }
        for (key, value) in dict {
            self.take(value, key, context);
        }
    }

    /// A row, column or stack.
    fn take_box(&mut self, value: &Value, context: &str) {
        let shown = leaves(value);
        // One made for one block: its width is the block's.
        if let [only] = shown.as_slice()
            && let Some(name) = self.known(shown_mod(only))
        {
            let wide = node_px(value).filter(|px| *px != 0.0);
            let own = node_px(only).filter(|px| *px != 0.0);
            let context_low = context.to_lowercase();
            let is_column_of_one = json::text(value, "type") == Some("column")
                && json::list(value, "children").len() == 1;
            let part = match wide {
                // The px of a row is a height: a bar, and the block a chip in it.
                Some(px) if px <= 80.0 && json::text(value, "type") == Some("row") => {
                    let is_bottom = spot(context, false).is_some_and(|at| at.spot == "bottom");
                    if AT_THE_TOP.is_in(&context_low) && !is_bottom {
                        keep(only).with("top-bar", px)
                    } else {
                        Part {
                            wide: own,
                            ..keep(only).with("bottom", px)
                        }
                    }
                }
                // A small head in a column of its own: the code fills the rest.
                Some(px) if px > 80.0 && own.is_some() && is_column_of_one => Part {
                    inner: own,
                    ..self.lone(only, wide, name, context)
                },
                Some(px) if px <= 80.0 && !context_low.contains("status") => {
                    let is_right = LAST_OR_RIGHT.is_in(&context_low);
                    keep(only).with(if is_right { "right" } else { "rail" }, px)
                }
                _ => self.lone(only, wide.or_else(|| node_px(only)), name, context),
            };
            self.add(name, part);
            return;
        }
        let named = refs(value);
        for name in self.names {
            if !named.contains(&name.as_str()) {
                continue;
            }
            let mut parts = tree_parts(value, name, self.piece(name));
            if parts.is_empty() {
                let own = shown.iter().filter(|leaf| shown_mod(leaf) == Some(name));
                parts = own
                    .map(|leaf| self.lone(leaf, node_px(leaf), name, context))
                    .collect();
            }
            self.found.entry(name.clone()).or_default().extend(parts);
        }
    }

    /// A block by itself: the words before it say where it goes.
    fn lone(&self, node: &Value, size: Option<f64>, name: &str, context: &str) -> Part {
        let mut base = keep(node);
        let low = context.to_lowercase();
        let chip = |base: Part, wide: Option<f64>| Part {
            wide,
            ..base.with("bottom", 28.0)
        };
        if let Some(px) = size.filter(|px| *px <= 2.0) {
            // 0 px only runs; 1 px in a row of the status bar grows when it has
            // something to show.
            if px != 0.0 && STATUS_ROW.is_in(&tail(context, 200).to_lowercase()) {
                return chip(base, Some(20.0));
            }
            return base.with("watch", px);
        }
        let some = |or: f64| size.filter(|px| *px != 0.0).unwrap_or(or);
        let id = json::text(node, "id");
        let piece = by_id(id.unwrap_or_default());
        if let Some(piece) = piece {
            // An id that only repeats the mod's name proves nothing.
            let proves = id != Some(name) || self.piece(name) == Some(piece);
            if is_swap(piece) && proves {
                return base.with(piece, size);
            }
            if piece == "status" && some(28.0) <= 60.0 {
                return base.with("bottom", some(28.0));
            }
            if piece == "rail" && some(44.0) <= 120.0 {
                return base.with("rail", some(44.0));
            }
        }
        let role = content(node).pointer("/props/role").and_then(Value::as_str);
        let role = role.filter(|role| !role.is_empty()).or(id);
        if size.is_some_and(|px| px <= 160.0) && BUTTON_ROLE.is_in(role.unwrap_or_default()) {
            if STATUS_ROW.is_in(&low) {
                return chip(base, size);
            }
            return base.with("tabs-beside", size);
        }
        let is_big = size.is_none_or(|px| px >= 200.0)
            && !STATUS_ROW_HERE.is_in(&tail(context, 160).to_lowercase());
        let mut at = spot(tail(context, 260), is_big).or_else(|| spot(context, is_big));
        if at.is_some_and(|at| ["right", "float"].contains(&at.spot))
            && size.is_some_and(|px| px < 100.0)
            && low.contains("status")
        {
            at = Some(Place::new("bottom"));
        }
        at = at.filter(|at| at.spot != "float");
        // Taller than a block of the sidebar and called a right one: the px is a
        // width.
        if size.is_some_and(|px| px >= 280.0)
            && RIGHT_COLUMN.is_in(head(&self.flat, 1500))
            && at.is_none_or(|at| at.spot == "side-extra")
        {
            at = Some(Place::new("right"));
        }
        if at.is_none() && size.is_some_and(|px| px != 0.0 && self.is_sidebar_size(px)) {
            at = Some(Place::after_agents());
        }
        let at = at.unwrap_or_else(|| {
            base.is_weak = true;
            match size {
                Some(px) if px < 140.0 => {
                    if px >= 40.0 && SIDEBAR.is_in(&self.docs.to_lowercase()) {
                        Place::after_agents()
                    } else {
                        Place::new("bottom")
                    }
                }
                _ => Place::new("right"),
            }
        });
        if size.is_some_and(|px| px > 60.0) {
            // A px in a bar is a width; a tall bottom block is a panel.
            if at.spot == "bottom" && STATUS_OR_BAR.is_in(&low) {
                return chip(base, size);
            }
            if ["tabs-beside", "top-bar"].contains(&at.spot) {
                return base.with("tabs-beside", size);
            }
        }
        let size = if ["panel", "right", "left"].contains(&at.spot) {
            size.filter(|px| *px >= 40.0)
                .or_else(|| self.sizes.get(name).copied().flatten())
        } else {
            size
        };
        at.part(size, base)
    }

    /// Whether the documents name this size beside the sidebar.
    fn is_sidebar_size(&self, px: f64) -> bool {
        let px = px.trunc();
        Pattern::new(format!(
            r"\b{px} ?px\b[^\n]{{0,60}}side ?bar|side ?bar[^\n]{{0,60}}\b{px} ?px\b"
        ))
        .is_in(&self.flat)
    }
}

#[cfg(test)]
#[path = "docs_tests.rs"]
mod tests;
