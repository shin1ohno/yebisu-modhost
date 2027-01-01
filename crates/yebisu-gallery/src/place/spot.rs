//! The best evidence for a mod's place in the window.

use serde_json::Value;

use super::{
    code::{CONFIRMED, Copy, Prints, by_code, confirms, layout_id},
    docs::{as_pane, doc_props, draws_nothing, flow, in_panel_stack, root_field, says_replaces},
    files::{Reader, Shown},
    json::{self, Dict, is_true, number, text},
    layout::{Part, Spot, is_root, is_single, is_swap},
    names::{OVERLAYS, SHEET_PARTS, by_name, piece, sheet_part},
    text::patterns,
    words::{BARS, How, Place, by_words, lead, size_near},
};

patterns! {
    /// It tells its parts apart as the shipped sidebar does.
    PART_PROP = r"props\(\)\??\.part\b|\bpart\b[^{}]*\}\s*=\s*(?:\w+\.)?props\(\)";
    TOP_WORD = r#"["'`]top["'`]"#;
    FOOT_WORD = r#"["'`]foot["'`]"#;
    HEADER_WORD = r"pane header|header";
    SCROLLS = r"overflow_y_scroll|uniform_list|\bList\.new";
    SIDEBAR_WORD = r"side ?bar";
    TAB_BAR_WORD = r"tab ?bar|tab strip|标签栏|タブバー";
}

/// A mod's place, and how sure that is.
#[derive(Clone, Debug)]
pub struct Found {
    /// From 0 to 100.
    pub score: f64,
    pub rule: &'static str,
    pub why: String,
    pub parts: Vec<Part>,
}

/// What is known about the mod whose place is looked for.
pub struct Subject<'a> {
    pub name: &'a str,
    pub about: &'a Dict,
    pub script: &'a str,
    pub docs: &'a str,
    /// Its parts in the documents' layout snippets.
    pub snippet: Vec<Part>,
    /// The entry is about it.
    pub is_lead: bool,
    /// The entry has no other mod with a view.
    pub is_alone: bool,
}

/// Where the repository's own layouts are.
pub struct Home<'a> {
    pub reader: &'a Reader,
    pub root: &'a std::path::Path,
    pub path: &'a str,
}

pub fn view_px(about: &Dict) -> Option<f64> {
    number(about.get("size"), 24.0, 1200.0)
}

fn view_px_or(about: &Dict, or: f64) -> f64 {
    view_px(about).unwrap_or(or)
}

fn sheet_parts() -> Vec<Part> {
    let parts = SHEET_PARTS.iter().map(|(part, at)| {
        let mut props = Dict::new();
        props.insert("part".to_owned(), (*part).into());
        Part {
            props: Some(props),
            ..Part::at(at)
        }
    });
    parts.collect()
}

/// The parts for a mod that takes the place of one shipped piece.
pub fn piece_parts(at: Spot, about: &Dict, script: &str) -> Vec<Part> {
    let part = match at {
        "sidebar" => {
            let tells_parts =
                PART_PROP.is_in(script) && TOP_WORD.is_in(script) && FOOT_WORD.is_in(script);
            if tells_parts {
                return sheet_parts();
            }
            Part::at("lists")
        }
        "status" => Part::sized("bottom", 28.0),
        "top-bar" => Part::sized("top-bar", view_px_or(about, 36.0)),
        "files" | "changes" => Part::sized(at, view_px(about)),
        _ => Part::at(at),
    };
    vec![part]
}

/// A copy of a shipped mod stands where that mod stands, with the props it is
/// given there.
pub fn clone_parts(of: &str, about: &Dict, script: &str) -> Vec<Part> {
    match of {
        "sheet-side" => sheet_parts(),
        "workspace-chrome" => {
            let mut props = Dict::new();
            props.insert("footer".to_owned(), true.into());
            let foot = Part {
                props: Some(props),
                ..Part::sized("side-foot", 69.0)
            };
            vec![Part::at("side-top"), foot]
        }
        of => piece_parts(piece(of).unwrap_or("right"), about, script),
    }
}

fn with_props(mut parts: Vec<Part>, props: Option<&Dict>) -> Vec<Part> {
    if let ([only], Some(props)) = (parts.as_mut_slice(), props)
        && !props.is_empty()
        && only.props.as_ref().is_none_or(Dict::is_empty)
    {
        only.props = Some(props.clone());
    }
    parts
}

/// The size of a spot that nobody gave one.
fn word_px(spot: Spot) -> Option<f64> {
    match spot {
        "side-extra" | "float" => None,
        "tabs-beside" => Some(96.0),
        "bottom" => Some(28.0),
        "top-bar" => Some(36.0),
        "top" => Some(40.0),
        "rail" => Some(48.0),
        "watch" => Some(0.0),
        _ => Some(320.0),
    }
}

/// The shipped mod its mod.json says it was cloned from.
fn cloned_from(about: &Dict) -> Option<&str> {
    let of = about.get("cloned_from")?;
    let named = |key| text(of, key).filter(|name| !name.is_empty());
    of.as_str()
        .or_else(|| named("name"))
        .or_else(|| named("mod"))
}

struct Search<'a> {
    subject: &'a Subject<'a>,
    /// Parts that show nothing but must run.
    runs: Vec<Part>,
}

impl Search<'_> {
    fn found(
        &self,
        score: f64,
        rule: &'static str,
        why: impl Into<String>,
        parts: Vec<Part>,
    ) -> Option<Found> {
        let more: Vec<Part> = self
            .runs
            .iter()
            .filter(|run| !parts.iter().any(|part| part.at == run.at))
            .cloned()
            .collect();
        Some(Found {
            score,
            rule,
            why: why.into(),
            parts: [parts, more].concat(),
        })
    }

    fn only_runs(&self) -> Option<Found> {
        if self.runs.is_empty() {
            return None;
        }
        self.found(20.0, "0 layout", "it must run", Vec::new())
    }
}

const SNIPPET: &str = "the documents' layout snippet";

pub fn in_window(subject: &Subject<'_>, home: &Home<'_>, prints: &Prints) -> Option<Found> {
    let Subject {
        name,
        about,
        script,
        docs,
        ..
    } = *subject;
    let of = cloned_from(about);
    let copy = prints.copy_of(script);
    let says = says_replaces(docs, name);
    let code = by_code(script);
    let title = about.get("title").and_then(Value::as_str);
    let named = by_name(name, title).filter(|spot| confirms(script, spot));
    let copied = copy
        .as_ref()
        .filter(|copy| copy.share >= 0.5 && piece(&copy.of).is_some());
    let same = of
        .filter(|of| piece(of).is_some())
        .or(copied.map(|copy| copy.of.as_str()));
    let is_piece = same
        .and_then(piece)
        .or(says)
        .or(named)
        .or(code.filter(|code| ["tabs", "spaces"].contains(code)));
    let hit = home
        .reader
        .from_layouts(home.root, home.path, name, is_piece);

    let mut snippet = subject.snippet.clone();
    // A block, but no word on where it goes.
    let is_weak = !snippet.is_empty() && snippet.iter().all(|part| part.is_weak);
    snippet.iter_mut().for_each(|part| part.is_weak = false);
    let weak = is_weak.then(|| std::mem::take(&mut snippet));
    // That layout is a page of the mod's own, shown when it wants; the documents say
    // where its block goes.
    let has_block = |part: &Part| !is_root(part.at) && !["watch", "whole"].contains(&part.at);
    let hit = hit.filter(|hit| {
        let is_page = hit.is_sure && hit.parts.iter().all(|part| part.at == "whole");
        !(is_page && snippet.iter().any(has_block))
    });

    if let Some(hit) = hit.as_ref().filter(|hit| hit.is_sure) {
        let takes_place = hit
            .parts
            .iter()
            .any(|part| is_swap(part.at) || is_root(part.at));
        return Some(Found {
            score: if takes_place { 97.0 } else { 88.0 },
            rule: "0 layout",
            why: format!("as in the author's {}", hit.file),
            parts: hit.parts.clone(),
        });
    }
    // Shown nowhere, but it must run.
    let only_runs = |hit: &&Shown| {
        hit.parts
            .iter()
            .all(|part| ["watch", "link"].contains(&part.at))
    };
    let mut runs = hit.as_ref().filter(only_runs).map(|hit| hit.parts.clone());
    let hit = hit.as_ref().filter(|_| runs.is_none());
    let mut all_runs = runs.take().unwrap_or_default();
    all_runs.extend(snippet.iter().filter(|part| part.at == "watch").cloned());
    let search = Search {
        subject,
        runs: all_runs,
    };
    if let Some(found) = search.told(&mut snippet, says, same, of) {
        return Some(found);
    }
    search.guessed(Clues {
        hit,
        weak,
        same,
        copy: copy.as_ref(),
        of,
        code,
        named,
    })
}

/// What is left when nobody says it outright.
struct Clues<'a> {
    hit: Option<&'a Shown>,
    /// Snippets without a word on where they go.
    weak: Option<Vec<Part>>,
    same: Option<&'a str>,
    copy: Option<&'a Copy>,
    of: Option<&'a str>,
    code: Option<Spot>,
    named: Option<Spot>,
}

impl Search<'_> {
    /// The documents or mod.json say it.
    fn told(
        &self,
        snippet: &mut [Part],
        says: Option<Spot>,
        same: Option<&str>,
        of: Option<&str>,
    ) -> Option<Found> {
        let Subject {
            name,
            about,
            script,
            docs,
            ..
        } = *self.subject;
        if let Some(at) = root_field(docs, name) {
            let field = if at == "toast" {
                "toast"
            } else {
                "terminal_menu"
            };
            let others = snippet.iter().filter(|part| !is_single(part.at)).cloned();
            let parts = [Part::at(at)].into_iter().chain(others).collect();
            let why = format!("the documents set {field} to it");
            return self.found(96.0, "7 docs", why, parts);
        }
        let is_list = |part: &&mut Part| ["spaces", "agents"].contains(&part.at);
        if says == Some("lists") && snippet.iter_mut().filter(|part| is_list(part)).count() == 1 {
            snippet
                .iter_mut()
                .filter(is_list)
                .for_each(|part| part.at = "lists");
        }
        if snippet.iter().any(|part| is_swap(part.at)) {
            return self.found(96.0, "7 docs", SNIPPET, snippet.to_vec());
        }
        let others: Vec<Dict> = snippet
            .iter()
            .filter_map(|part| part.props.clone())
            .collect();
        let given = if same.is_some() || says.is_some() {
            doc_props(docs, name, &others, says.or(same.and_then(piece)))
        } else {
            None
        };
        if same == Some("sheet-side")
            && let Some(given) = &given
            && is_true(given.get("part"))
        {
            // The documents use one part of this sidebar, or one of its own.
            let part = given
                .get("part")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let listed = says.filter(|says| ["lists", "spaces", "agents"].contains(says));
            let at = sheet_part(part).or(listed).unwrap_or("lists");
            let part_of = Part {
                props: Some(given.clone()),
                ..Part::at(at)
            };
            let why = format!("a copy of sheet-side, its documents use part {part}");
            return self.found(94.0, "6 clone", why, vec![part_of]);
        }
        if let Some(of) = of.filter(|of| piece(of).is_some()) {
            let parts = with_props(clone_parts(of, about, script), given.as_ref());
            return self.found(94.0, "6 clone", format!("a copy of {of}"), parts);
        }
        if let Some(says) = says
            && !(says == "status" && !snippet.is_empty())
        {
            let why = format!("the documents put it where Herdr's {says} is");
            let parts = match same {
                Some(of @ ("sheet-side" | "workspace-chrome")) => clone_parts(of, about, script),
                _ => with_props(piece_parts(says, about, script), given.as_ref()),
            };
            return self.found(92.5, "7 replaces", why, parts);
        }
        if let Some(found) = self.beside_its_button(snippet) {
            return Some(found);
        }
        if let Some(first) = snippet.first() {
            if draws_nothing(script, docs) && !has_overlay(about) {
                return Some(Found {
                    score: 87.0,
                    rule: "7 docs",
                    why: format!("{SNIPPET}; it draws nothing, so it gets no room"),
                    parts: vec![first.clone().with("watch", 0.0)],
                });
            }
            return self.found(87.0, "7 docs", SNIPPET, snippet.to_vec());
        }
        if in_panel_stack(&format!("{docs}{script}"), name) {
            let why = "it joins the panels beside Files and Changes";
            let part = Part::sized("right", view_px_or(about, 368.0));
            return self.found(87.0, "7 docs", why, vec![part]);
        }
        None
    }

    /// Only its button is spelled out: the view itself goes where the first sentence
    /// says.
    fn beside_its_button(&self, snippet: &[Part]) -> Option<Found> {
        let bars = ["tabs-beside", "bottom", "top-bar", "side-foot"];
        let is_button = |part: &Part| {
            part.props.is_some()
                && part.px.is_some_and(|px| px != 0.0 && px <= 120.0)
                && bars.contains(&part.at)
        };
        if snippet.is_empty() || !snippet.iter().all(is_button) {
            return None;
        }
        let Subject {
            name,
            about,
            script,
            docs,
            ..
        } = *self.subject;
        let (place, how) = by_words(docs, name)?;
        let pieces = ["spaces", "agents", "tabs", "files", "changes", "sidebar"];
        let is_piece = pieces.contains(&place.spot) && how == How::Lead;
        if !is_piece || !confirms(script, place.spot) {
            return None;
        }
        let why = format!(
            "its recipe says so (lead: {}), beside its own button",
            place.spot
        );
        let mut parts = piece_parts(place.spot, about, script);
        parts.extend_from_slice(snippet);
        self.found(90.0, "8 words", why, parts)
    }

    /// The code, the name or the words tell it.
    fn guessed(&self, clues: Clues<'_>) -> Option<Found> {
        let Subject {
            name,
            about,
            script,
            docs,
            is_lead,
            is_alone,
            ..
        } = *self.subject;
        let is_main = is_lead || is_alone;
        let weak = clues.weak.as_ref();
        if let Some(weak) = weak.filter(|_| !is_main) {
            return self.found(80.0, "7 docs", SNIPPET, weak.clone());
        }
        if let Some(same) = clues.same {
            let share = clues.copy.map_or(0.0, |copy| copy.share * 100.0);
            let why = format!("holds {} % of the shipped {same}", share.round_ties_even());
            return self.found(86.0, "6 same code", why, clone_parts(same, about, script));
        }
        if let Some(hit) = clues.hit
            && self.runs.is_empty()
        {
            return Some(Found {
                score: 85.0,
                rule: "0 layout",
                why: format!("as in the author's {}, a test file", hit.file),
                parts: hit.parts.clone(),
            });
        }
        let copies_overlay = clues
            .copy
            .is_some_and(|copy| copy.share >= 0.5 && OVERLAYS.contains(&copy.of.as_str()));
        if copies_overlay || clues.of.is_some_and(|of| OVERLAYS.contains(&of)) {
            return self.only_runs();
        }
        if draws_nothing(script, docs) && !has_overlay(about) {
            return Some(Found {
                score: 84.0,
                rule: "8 code",
                why: "it draws nothing, so it only runs in a block without size".to_owned(),
                parts: vec![Part::sized("watch", 0.0)],
            });
        }
        if clues.code == Some("toast") {
            let why = "it reads a notification's props";
            return self.found(85.0, "8 code", why, vec![Part::at("toast")]);
        }
        let words = self.words(is_main, weak);
        if let Some((place, how)) = words
            && (how == How::Lead && place.spot != "panel" || weak.is_some())
        {
            let is_sure = how == How::Lead && weak.is_some();
            return self.worded(place, how, weak, if is_sure { 85.0 } else { 70.0 });
        }
        if let Some(pane) = as_pane(docs, name) {
            let part = if pane.is_down() {
                Part::sized("bottom", 260.0)
            } else {
                Part::sized("right", view_px_or(about, 320.0).max(480.0))
            };
            let command = pane.command;
            let why =
                format!("the documents open it with {command}, so it stands beside the terminals");
            return self.found(82.0, "7 docs", why, vec![part]);
        }
        if let Some(weak) = weak {
            return self.found(80.0, "7 docs", SNIPPET, weak.clone());
        }
        let low = docs.to_lowercase();
        let named = match clues.named {
            Some("header") if clues.code != Some("header") && !low.contains("pane header") => {
                Some("top-bar")
            }
            named => named,
        };
        if let Some(named) = named {
            let score = if clues.named == Some(named) && clues.code == Some(named) {
                80.0
            } else {
                74.0
            };
            let why = format!("its name and code say {named}");
            return self.found(score, "8 name", why, piece_parts(named, about, script));
        }
        match clues.code {
            Some("header") if HEADER_WORD.is_in(&low) => {
                let part = Part::sized("header", 30.0);
                return self.found(78.0, "8 code", "it reads the pane it sits on", vec![part]);
            }
            Some("float") => {
                let part = Part {
                    edge: Some("right"),
                    align: Some("center"),
                    ..Part::at("float")
                };
                let why = "it asks for its floating placement()";
                return self.found(76.0, "8 code", why, vec![part]);
            }
            Some("tabs") if TAB_BAR_WORD.is_in(&low) => {
                let why = "it selects, opens and closes tabs like a tab bar";
                return self.found(72.0, "8 code", why, vec![Part::at("tabs")]);
            }
            _ => {}
        }
        if let Some((place, how)) = words {
            let score = if how == How::Lead { 70.0 } else { 64.0 };
            return self.worded(place, how, weak, score);
        }
        self.only_runs()
    }

    /// What the words say, unless something speaks against it.
    fn words(&self, is_main: bool, weak: Option<&Vec<Part>>) -> Option<(Place, How)> {
        let Subject {
            name,
            about,
            script,
            docs,
            ..
        } = *self.subject;
        let own = if is_main {
            docs.to_owned()
        } else {
            let flow = flow(docs);
            let lines: Vec<&str> = flow
                .split('\n')
                .filter(|line| line.contains(name))
                .collect();
            lines.join("\n")
        };
        let (place, how) = by_words(&own, name)?;
        // A block that takes the space it gets is no bar.
        let takes_space = weak
            .and_then(|weak| weak.first())
            .is_some_and(|part| part.px.is_none());
        if takes_space && how != How::Lead && place.spot != "watch" && BARS.contains(&place.spot) {
            return None;
        }
        let is_foreign = how == How::Lead && !is_main;
        let cannot_close =
            ["menu", "toast"].contains(&place.spot) && !script.contains("closeOverlay");
        let is_denied = CONFIRMED.contains(&place.spot) && !confirms(script, place.spot);
        // A dialog with a menu entry of its own; the sentence speaks of something else
        // that floats.
        let mut menu = json::list_of(about, "palette").iter();
        let is_dialog = place.spot == "float"
            && !script.contains("placement(")
            && has_overlay(about)
            && menu.any(|item| text(item, "command") == Some("mod.open"));
        (!is_foreign && !cannot_close && !is_denied && !is_dialog).then_some((place, how))
    }

    fn worded(
        &self,
        place: Place,
        how: How,
        weak: Option<&Vec<Part>>,
        score: f64,
    ) -> Option<Found> {
        let Subject {
            name,
            about,
            script,
            docs,
            ..
        } = *self.subject;
        let spot = place.spot;
        let is_list = ["bottom", "top-bar", "top"].contains(&spot)
            && how != How::Lead
            && weak.is_none()
            && size_near(docs, name).is_none_or(|px| px == 0.0)
            && view_px(about).is_none()
            && SCROLLS.is_in(script);
        if is_list {
            // A sentence about something else: a scrolling list is no bar.
            let (_, first) = lead(docs);
            let (part, why) = if SIDEBAR_WORD.is_in(&first.to_lowercase()) {
                let why = "its first sentence names the sidebar";
                (Place::after_agents().part(None, Part::default()), why)
            } else {
                (Part::sized("right", 320.0), "nothing says where it goes")
            };
            let why = format!("a scrolling list ({why})");
            return self.found(score, "8 words", why, vec![part]);
        }
        let given = if BARS.contains(&spot) {
            None
        } else {
            view_px(about)
        };
        let size = size_near(docs, name)
            .filter(|px| *px != 0.0)
            .or(given)
            .or(word_px(spot));
        let mut parts = if is_swap(spot) || is_root(spot) || spot == "status" {
            piece_parts(spot, about, script)
        } else {
            vec![place.part(size, Part::default())]
        };
        if let (Some(shown), Some(first)) = (weak.and_then(|weak| weak.first()), parts.first_mut())
        {
            *first = Part {
                at: first.at,
                after: first.after.take(),
                before: first.before.take(),
                wide: first.wide,
                props: first.props.take().or_else(|| shown.props.clone()),
                px: shown.px.or(first.px),
                ..shown.clone()
            };
        }
        let why = format!("its recipe says so ({}: {spot})", how.words());
        self.found(
            if weak.is_some() { 84.0 } else { score },
            "8 words",
            why,
            parts,
        )
    }
}

pub fn has_overlay(about: &Dict) -> bool {
    about.get("overlay").is_some_and(Value::is_object)
}

/// The id the code of a mod asks the layout for.
pub fn wanted_id(script: &str) -> Option<String> {
    layout_id(script, &super::windows::MAIN_IDS)
}
