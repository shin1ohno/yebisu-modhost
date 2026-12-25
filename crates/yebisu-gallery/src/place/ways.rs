//! The ways in to a mod entry, the best first. The places of all its mods go
//! into one window where they fit together.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use serde_json::Value;

use super::{
    docs::{as_pane, from_docs, whole_name},
    files::{below, sources},
    json::{self, Dict, is_true, number, text},
    layout::{Part, SIDES, Spot, is_root, refs, tidy},
    names::{by_name, piece},
    needs::named_in,
    plan::{Draft, ModFolder, Taken, Way},
    shown::tree_parts,
    spot::{Found, Home, Subject, has_overlay, in_window, view_px, wanted_id},
    text::{Pattern, literal, patterns},
    window::clash,
    words::lead,
};
use crate::Result;

/// Commands of the app that show something.
const OPENERS: [&str; 7] = [
    "mod.open",
    "tab.new",
    "pane.split",
    "layout.show",
    "layout.toggle",
    "layout.select",
    "layout.switch",
];

/// Ids of Herdr's own window.
const MAIN_IDS: [&str; 12] = [
    "sidebar",
    "panel",
    "panel-body",
    "files",
    "changes",
    "tabs",
    "main",
    "work",
    "spaces",
    "agents",
    "sheet",
    "root",
];

/// A command that works only while its mod is shown.
const COMMAND: &str = "9 command";

patterns! {
    NOT_SLUG = r"[^A-Za-z0-9_-]+";
    HANDLES_OVERLAY = r"closeOverlay|\boverlay\b";
    DIALOG = r"dialog|pop-?up|overlay|palette|launcher|menu|picker|window|弹窗|对话框";
    DRIVES_PANEL = r#"layout\.select["'`]\s*,\s*\{[^}]*panel-body"#;
}

/// A name for files and folders.
pub fn slug(name: &str, most: usize) -> String {
    let name = NOT_SLUG.replace(name, |_| "-".to_owned());
    let name = name.trim_matches('-');
    let name = if name.is_empty() { "item" } else { name };
    name.chars().take(most).collect()
}

/// The mod the entry is about: named like its folder, its repository or its
/// title. None if several could be.
fn principal(names: &[&String], path: &str, repository: &str, docs: &str) -> Option<String> {
    let folder = path.rsplit('/').next().unwrap_or_default();
    let own = repository.rsplit("__").next().unwrap_or_default();
    let (title, _) = lead(docs);
    let want: Vec<String> = [folder, own, &title]
        .into_iter()
        .filter(|name| !name.is_empty())
        .map(|name| slug(name, 40).to_lowercase())
        .collect();
    let words: BTreeSet<String> = want.join("-").split('-').map(str::to_owned).collect();
    let distance = |name: &str| -> (u8, usize, i64) {
        let name = name.to_lowercase();
        for (at, want) in want.iter().enumerate() {
            if name == *want {
                return (0, at, 0);
            }
            if want.contains(&name) || name.contains(want.as_str()) {
                let length = |text: &str| text.chars().count();
                let far = length(&name).abs_diff(length(want));
                return (1, at, i64::try_from(far).unwrap_or(i64::MAX));
            }
        }
        let parts: BTreeSet<&str> = name.split('-').collect();
        let shared = parts.iter().filter(|part| words.contains(**part)).count();
        (2, 0, -i64::try_from(shared).unwrap_or_default())
    };
    let best = names.iter().min_by_key(|name| distance(name))?;
    (names.len() == 1 || distance(best).0 < 2).then(|| (*best).clone())
}

/// Whether the parts take little room, so that another way in matters more.
fn is_small(parts: &[Part]) -> bool {
    let bars = [
        "tabs-beside",
        "side-extra",
        "bottom",
        "watch",
        "top-bar",
        "rail",
        "float",
    ];
    parts.iter().all(|part| {
        bars.contains(&part.at) && part.px.unwrap_or_default() <= 80.0
            || ["watch", "tabs-beside"].contains(&part.at)
            || part.wide.is_some_and(|wide| wide != 0.0)
    })
}

/// The places of the mods through which others are seen.
pub(super) type ShownBy = BTreeMap<String, Vec<Part>>;

/// A mod that only collects, in a block without size, is seen through another
/// mod of the author's layout: that one comes too.
pub(super) fn show_through(draft: &mut Draft<'_>) -> Result<ShownBy> {
    let mut shown_by = ShownBy::new();
    let own: Vec<String> = draft.own.iter().cloned().collect();
    let root = draft.entry.root;
    let path = below(&draft.plan.base, root);
    // The path of the whole repository is a folder too, in the rules.
    let path = if path.is_empty() { "." } else { &path };
    for name in own {
        let has_view = draft.plan.mods.get(&name).is_some_and(|of| of.has_view);
        let is_done = shown_by
            .keys()
            .any(|name| draft.plan.mods.contains_key(name));
        if !has_view || is_done {
            continue;
        }
        let Some(hit) = draft.reader.from_layouts(root, path, &name, None) else {
            continue;
        };
        if hit.is_sure || hit.parts.iter().any(|part| part.at != "watch") {
            continue;
        }
        let layouts = draft.reader.layouts(root);
        let Some((_, layout)) = layouts.iter().find(|(file, _)| *file == hit.file) else {
            continue;
        };
        let me = whole_name(&name);
        let mut best: Option<(usize, String, std::path::PathBuf, Vec<Part>)> = None;
        let others: BTreeSet<&str> = refs(layout)
            .into_iter()
            .filter(|other| !draft.own.contains(*other))
            .collect();
        for other in others {
            let folder = draft.reader.in_repository(root, &draft.plan.base, other);
            let Some(folder) = folder else {
                continue;
            };
            let script = sources(&folder);
            let times = me.all(&script).len();
            if times == 0 || best.as_ref().is_some_and(|(most, ..)| times <= *most) {
                continue;
            }
            let copied = draft.planner.shipped.prints.copy_of(&script);
            let spot = copied
                .and_then(|copy| piece(&copy.of))
                .or_else(|| by_name(other, None));
            let mut parts = tidy(tree_parts(layout, other, spot));
            parts.retain(|part| !["watch", "link"].contains(&part.at));
            if !parts.is_empty() {
                best = Some((times, other.to_owned(), folder, parts));
            }
        }
        if let Some((_, other, folder, mut parts)) = best {
            if !draft.plan.mods.contains_key(&other) {
                draft.take(&other, &folder, Taken::SAME_REPOSITORY)?;
            }
            parts.iter_mut().for_each(|part| part.of.clone_from(&other));
            shown_by.insert(name, parts);
        }
    }
    Ok(shown_by)
}

/// The ways of one mod, before the windows are put together.
struct Mine<'a> {
    name: &'a str,
    ways: Vec<Way>,
}

impl Mine<'_> {
    fn add(&mut self, score: f64, rule: &'static str, open: Option<&str>, args: Dict) {
        self.ways.push(Way {
            rule,
            score,
            open: open.map(str::to_owned),
            args,
            of: self.name.to_owned(),
            ..Way::default()
        });
    }

    fn add_own(&mut self, score: f64, rule: &'static str) {
        let mut args = Dict::new();
        args.insert("name".to_owned(), self.name.into());
        self.add(score, rule, Some("mod.open"), args);
    }
}

/// What is the same for all mods of the entry.
struct Entry<'d> {
    draft: &'d Draft<'d>,
    lead: Option<String>,
    views: Vec<&'d String>,
    /// Mods that another of the entry's mods opens.
    opened: BTreeSet<String>,
    shown_by: ShownBy,
    /// All bindings on one line.
    keys: String,
}

impl Entry<'_> {
    fn is_lead(&self, name: &str) -> bool {
        self.lead.as_deref() == Some(name)
    }

    fn has_sibling_with(&self, name: &str) -> bool {
        let quoted = Pattern::new(format!(r#"["'`]{}["'`]"#, literal(name)));
        self.draft
            .own
            .iter()
            .filter(|other| *other != name)
            .any(|other| quoted.is_in(self.draft.script(other)))
    }
}

fn palette(about: &Dict) -> impl Iterator<Item = &Value> {
    about
        .get("palette")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|item| item.is_object())
}

pub(super) fn add_ways(draft: &mut Draft<'_>, shown_by: ShownBy) {
    let prints = &draft.planner.shipped.prints;
    let views: Vec<&String> = draft
        .own
        .iter()
        .filter(|name| draft.plan.mods.get(*name).is_some_and(|of| of.has_view))
        .collect();
    let lead = principal(
        &views,
        draft.entry.path,
        draft.entry.repository,
        &draft.docs,
    );
    let pieces: BTreeMap<String, Option<Spot>> = views
        .iter()
        .map(|name| {
            let copy = prints.copy_of(draft.script(name));
            ((*name).clone(), copy.and_then(|copy| piece(&copy.of)))
        })
        .collect();
    let sizes: BTreeMap<String, Option<f64>> = draft
        .own
        .iter()
        .filter_map(|name| Some((name.clone(), view_px(&draft.plan.mods.get(name)?.about))))
        .collect();
    let mut hints = from_docs(&draft.docs, &draft.own, &pieces, &sizes);
    let mut opened = BTreeSet::new();
    for name in &draft.own {
        let (opens, _) = named_in(draft.script(name));
        opened.extend(opens.into_iter().filter(|other| other != name));
    }
    let keys: Dict = draft
        .plan
        .keys
        .iter()
        .map(|(section, binds)| (section.clone(), binds.clone().into()))
        .collect();
    let entry = Entry {
        draft,
        lead,
        views,
        opened,
        shown_by,
        keys: json::dict_line(&keys),
    };
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    let (mut ways, mut notes) = (Vec::new(), Vec::new());
    for name in &entry.draft.own {
        let Some(of) = entry.draft.plan.mods.get(name) else {
            continue;
        };
        let hint = hints.remove(name).unwrap_or_default();
        let (window, mine) = one_mod(&entry, name, of, hint, &mut notes);
        ways.extend(mine);
        if let Some(window) = window {
            found.insert(name.clone(), window);
        }
    }
    for (name, window) in &mut found {
        settle(&entry, name, window, &ways, &mut notes);
    }
    ways.extend(windows(&entry, found));
    let is_way = |way: &Way| way.open.is_some() || way.window.is_some();
    if !ways.iter().any(is_way) {
        for name in &entry.views {
            let mut mine = Mine {
                name,
                ways: Vec::new(),
            };
            mine.add_own(20.0, "9 dialog");
            ways.extend(mine.ways);
        }
    }
    let rank = |way: &Way| {
        let is_leading = entry.is_lead(&way.of) || way.with.iter().any(|name| entry.is_lead(name));
        if way.score >= 20.0 && is_leading {
            way.score + 4.0
        } else {
            way.score
        }
    };
    ways.sort_by(|one, other| {
        let is_command = |way: &Way| way.rule == COMMAND;
        is_command(one)
            .cmp(&is_command(other))
            .then_with(|| rank(other).total_cmp(&rank(one)))
            .then_with(|| one.rule.cmp(other.rule))
            .then_with(|| one.of.cmp(&other.of))
    });
    draft.plan.ways.extend(ways);
    draft.plan.notes.extend(notes);
}

/// Its place in the window, and all other ways to it.
fn one_mod(
    entry: &Entry<'_>,
    name: &str,
    of: &ModFolder,
    hint: Vec<Part>,
    notes: &mut Vec<String>,
) -> (Option<Found>, Vec<Way>) {
    let mut mine = Mine {
        name,
        ways: Vec::new(),
    };
    let about = &of.about;
    let script = entry.draft.script(name);
    let docs = entry.draft.docs.as_str();
    let window = window_of(entry, name, of, hint);
    let is_opened = entry.opened.contains(name);
    // A mod made for a whole tab gets one; a pane is as good as a dock beside
    // the terminals.
    if of.has_view
        && let Some(pane) = as_pane(docs, name)
    {
        let is_tab = pane.command == "tab.new";
        let is_called = is_opened && !entry.is_lead(name);
        let score = if is_tab && !is_called { 84.0 } else { 25.0 };
        let rule = if is_tab { "7 docs" } else { "7 command" };
        mine.add(score, rule, Some(pane.command), pane.args);
    }
    let mut is_aside = false;
    if has_overlay(about) {
        let (score, aside) = overlay(entry, name, of, window.as_ref());
        is_aside = aside;
        mine.add_own(score, "2 overlay");
    }
    for item in palette(about) {
        let Some(command) = text(item, "command") else {
            continue;
        };
        let args = item.get("args").and_then(Value::as_object).cloned();
        let (score, rule) = if !OPENERS.contains(&command) {
            (1.0, COMMAND)
        } else if command.starts_with("layout.") || is_aside && command == "mod.open" {
            // Toggling a node needs a window that has it.
            (55.0, "3 palette")
        } else {
            (92.0, "3 palette")
        };
        mine.add(score, rule, Some(command), args.unwrap_or_default());
        if let Some(way) = mine.ways.last_mut() {
            way.title = text(item, "title").map(str::to_owned);
        }
    }
    add_keys(entry, name, is_aside, &mut mine);

    let mut window = window.filter(|window| !window.parts.is_empty() || window.score >= 60.0);
    if is_true(about.get("link_handlers")) {
        match &mut window {
            Some(window) if window.score >= 60.0 => {
                if !window.parts.is_empty() && !window.parts.iter().any(|part| part.at == "link") {
                    window.parts.push(Part::at("link"));
                }
            }
            window => {
                *window = Some(Found {
                    score: 89.0,
                    rule: "5 link",
                    why: "it opens links from terminals".to_owned(),
                    parts: vec![Part::at("link")],
                });
            }
        }
    }
    let mut window = window.filter(|window| !window.parts.is_empty());
    let has_way = mine.ways.iter().any(|way| way.rule != COMMAND);
    if window.is_none() && !has_way {
        window = last_resort(entry, name, of, script, &mut mine, notes);
    }
    (window, mine.ways)
}

fn window_of(entry: &Entry<'_>, name: &str, of: &ModFolder, hint: Vec<Part>) -> Option<Found> {
    let draft = entry.draft;
    let about = &of.about;
    let subject = Subject {
        name,
        about,
        script: draft.script(name),
        docs: &draft.docs,
        snippet: hint,
        is_lead: entry.is_lead(name),
        is_alone: entry.views.len() == 1,
    };
    let home = Home {
        reader: &draft.reader,
        root: draft.entry.root,
        path: draft.entry.path,
    };
    let mut window = None;
    if of.has_view {
        window = in_window(&subject, &home, &draft.planner.shipped.prints);
    }
    let shows = |part: &&Part| is_root(part.at) || part.at == "watch";
    let is_settled = window.as_ref().is_some_and(|window| {
        window.score >= 94.0 && window.parts.iter().any(|part| !shows(&part))
    });
    let place = match about.get("place") {
        Some(place) => place.as_str().unwrap_or_default(),
        None if of.has_view => "right",
        None => "none",
    };
    let side = SIDES.into_iter().find(|side| *side == place);
    if let Some(side) = side
        && of.has_view
        && !is_settled
    {
        let dock = dock(side, about);
        let kept = window.iter().flat_map(|window| window.parts.iter());
        let kept = kept.filter(shows).filter(|part| part.at != dock.at);
        let parts = [dock.clone()].into_iter().chain(kept.cloned()).collect();
        window = Some(Found {
            score: 95.0,
            rule: "1 place",
            why: format!("mod.json docks it {side}"),
            parts,
        });
    }
    let is_called = entry.opened.contains(name);
    // A sibling opens it when it is wanted, or it is the menu of a sibling's
    // list, not of the terminals.
    window = window.filter(|window| {
        let is_wanted = window.score < 85.0 && !entry.is_lead(name);
        let is_menu = window.rule.starts_with('6') && window.parts == [Part::at("menu")];
        !(is_called && (is_wanted || is_menu))
    });
    if let Some(through) = entry.shown_by.get(name) {
        let by = through.first().map_or("", |part| part.of.as_str());
        let mut parts = window.map(|window| window.parts).unwrap_or_default();
        if parts.is_empty() {
            parts.push(Part::sized("watch", 0.0));
        }
        parts.extend(through.iter().cloned());
        window = Some(Found {
            score: 90.0,
            rule: "0 layout",
            why: format!("it works through {by} in the author's layout"),
            parts,
        });
    }
    window
}

/// The block for the side mod.json names.
fn dock(side: Spot, about: &Dict) -> Part {
    let size = about.get("size");
    let is_nothing = size.and_then(Value::as_f64) == Some(0.0)
        || number(size, 0.0, 1200.0).is_some_and(|px| px != 0.0 && px <= 2.0);
    if is_nothing {
        return Part::sized("watch", 0.0);
    }
    let px = view_px(about).unwrap_or(320.0);
    let at = if side == "top" && px <= 60.0 {
        "top-bar"
    } else {
        side
    };
    Part::sized(at, px)
}

/// How good `mod.open` is for a mod with an overlay of its own, and whether it
/// is only a little dialog that its block opens.
fn overlay(entry: &Entry<'_>, name: &str, of: &ModFolder, window: Option<&Found>) -> (f64, bool) {
    let about = &of.about;
    let overlay = about.get("overlay").unwrap_or(&Value::Null);
    let size = |key: &str| overlay.get(key).and_then(Value::as_f64);
    let (wide, high) = (size("width"), size("height"));
    let has_no_frame = text(overlay, "frame") == Some("none");
    let is_at_least =
        |score: f64| window.is_some_and(|window| window.score >= score && !window.parts.is_empty());
    let mut is_tiny = wide.is_some_and(|wide| {
        wide == 1.0 && has_no_frame
            || wide > 1.0 && wide <= 360.0 && high.is_none_or(|high| high > 1.0 && high <= 320.0)
    });
    let mut opens_itself = super::code::opens_itself(entry.draft.script(name), name);
    let mut is_menu = text(overlay, "kind") == Some("popup") && (is_tiny || opens_itself);
    let mut is_asked = entry.keys.contains(&format!("mod.open:{name}"))
        || palette(about).any(|item| text(item, "command") == Some("mod.open"));
    let is_field = window.is_some_and(|window| {
        window
            .parts
            .iter()
            .any(|part| ["menu", "toast"].contains(&part.at))
    });
    if is_field {
        // There it is only the size of the menu.
        (is_tiny, is_menu, is_asked) = (true, false, false);
    }
    let is_told = Pattern::new(format!(r"mod\.open\b[^\n]{{0,24}}?\b{}\b", literal(name)))
        .is_in(&entry.draft.docs);
    // A view that only starts something and closes.
    let is_starter = wide == Some(1.0) && (high == Some(1.0) || has_no_frame);
    if is_starter {
        let is_way = is_asked || window.is_none_or(|window| window.score < 80.0);
        (is_tiny, is_menu, opens_itself, is_asked) = (!is_way, false, false, is_way);
    }
    // Its own little dialog (rename, sort), opened from the block.
    let is_aside = is_tiny && opens_itself && is_at_least(64.0);
    let is_seen = window.is_some_and(|window| {
        window.score >= 70.0 && !(is_small(&window.parts) && window.score < 94.0)
    });
    let score = if is_aside || is_starter && is_tiny {
        50.0
    } else if is_asked && !is_tiny {
        95.0
    } else if is_tiny && is_seen {
        50.0
    } else if is_menu && !opens_itself {
        86.5
    } else if opens_itself && !is_asked && !is_told && is_at_least(64.0) {
        66.0
    } else {
        93.0
    };
    (score, is_aside)
}

fn add_keys(entry: &Entry<'_>, name: &str, is_aside: bool, mine: &mut Mine<'_>) {
    let own = Pattern::whole(&format!(r"{}\.[\w-]+", literal(name)));
    for binds in entry.draft.plan.keys.values() {
        for action in binds.values() {
            let command = match action {
                Value::String(text) => text,
                action => text(action, "command").unwrap_or_default(),
            };
            let args = action.get("args").and_then(Value::as_object);
            if action.as_str() == Some(&format!("mod.open:{name}")) {
                mine.add_own(if is_aside { 55.0 } else { 92.0 }, "4 key");
            } else if own.is_in(command)
                && !mine
                    .ways
                    .iter()
                    .any(|way| way.open.as_deref() == Some(command))
            {
                mine.add(
                    1.0,
                    COMMAND,
                    Some(command),
                    args.cloned().unwrap_or_default(),
                );
            } else if let Some(args) = args {
                let shown = args.get("mod").or_else(|| args.get("name"));
                if shown.and_then(Value::as_str) == Some(name) {
                    mine.add(90.0, "4 key", Some(command), args.clone());
                }
            }
        }
    }
}

/// Nothing says where it goes.
fn last_resort(
    entry: &Entry<'_>,
    name: &str,
    of: &ModFolder,
    script: &str,
    mine: &mut Mine<'_>,
    notes: &mut Vec<String>,
) -> Option<Found> {
    if entry.has_sibling_with(name) && !entry.is_lead(name) {
        mine.add(0.0, "9 helper", None, Dict::new());
        return None;
    }
    if !of.has_view {
        mine.add(0.0, "9 broken", None, Dict::new());
        return None;
    }
    let is_dialog = HANDLES_OVERLAY.is_in(script)
        && !super::code::opens_itself(script, name)
        && DIALOG.is_in(&words_of_dialog(&entry.draft.docs, name));
    if is_dialog {
        mine.add_own(40.0, "9 dialog");
        notes.push(format!(
            "{name}: nothing says where it goes; it closes itself like a dialog, so it opens as one"
        ));
        return None;
    }
    notes.push(format!(
        "{name}: nothing says where it goes, so it is docked on the right; switch the layout to remove it"
    ));
    Some(Found {
        score: 30.0,
        rule: "9 dock",
        why: "nothing says where it goes".to_owned(),
        parts: vec![Part::sized("right", view_px(&of.about).unwrap_or(320.0))],
    })
}

fn words_of_dialog(docs: &str, name: &str) -> String {
    let (title, first) = lead(docs);
    let calls = Pattern::new(format!(
        r"(openOverlay\(\s*\{{[^}}\n]{{0,60}}|mod\.open[^\n]{{0,24}})\b{}\b",
        literal(name)
    ));
    let calls: Vec<String> = calls
        .all(docs)
        .iter()
        .map(|call| call.text(1).to_owned())
        .collect();
    let calls = calls
        .join(" ")
        .replace("openOverlay", "dialog")
        .replace("mod.open", "dialog");
    format!("{title} {first}").to_lowercase() + &calls
}

/// Gives the parts their ids and the last corrections.
fn settle(
    entry: &Entry<'_>,
    name: &str,
    window: &mut Found,
    ways: &[Way],
    notes: &mut Vec<String>,
) {
    let script = entry.draft.script(name);
    let about = entry.draft.plan.mods.get(name).map(|of| &of.about);
    let said = [
        script,
        &about.map(json::dict_line).unwrap_or_default(),
        &entry.keys,
    ]
    .concat();
    let is_said = |id: &str| Pattern::new(format!(r#"["'`:]{}["'`]"#, literal(id))).is_in(&said);
    let want = wanted_id(script);
    for part in &mut window.parts {
        if part.of.is_empty() {
            name.clone_into(&mut part.of);
        }
        let around = part.around.iter().rev().find(|id| {
            !MAIN_IDS.contains(&id.as_str()) && part.id.as_ref() != Some(id) && is_said(id)
        });
        part.around = around.cloned().into_iter().collect();
        let named = ["right", "left", "bottom", "panel", "side-extra", "top"];
        if part.id.is_none() && named.contains(&part.at) {
            part.id.clone_from(&want);
        }
    }
    if window.rule.starts_with('8') {
        notes.push(format!("{name}: position guessed, {}", window.why));
    }
    if window.parts.iter().all(|part| part.at == "watch") {
        let has_commands = ways.iter().any(|way| way.rule == COMMAND && way.of == name);
        let how = if has_commands {
            ", through its commands"
        } else {
            ""
        };
        notes.push(format!(
            "{name}: it shows nothing by itself; it works while this layout is shown{how}"
        ));
    }
    // Only a mod that works the panel stack itself lives in it: Herdr's tab bar
    // hides strange panels when the space changes.
    let is_beside = |parts: &[Part]| parts.iter().any(|part| part.at == "tabs-beside");
    if !(DRIVES_PANEL.is_in(script) && is_beside(&window.parts)) {
        for part in window.parts.iter_mut().filter(|part| part.at == "panel") {
            part.at = "right";
            let own = about.and_then(view_px).unwrap_or(368.0);
            part.px = Some(part.px.filter(|px| *px != 0.0).unwrap_or(own));
        }
    }
}

/// One window for all places, a second one only for mods that want the same
/// spot.
fn windows(entry: &Entry<'_>, found: BTreeMap<String, Found>) -> Vec<Way> {
    let mut order: Vec<(String, Found)> = found.into_iter().collect();
    let rank = |(name, window): &(String, Found)| {
        window.score + if entry.is_lead(name) { 3.0 } else { 0.0 }
    };
    order.sort_by(|one, other| {
        let is_sure = |(_, window): &(String, Found)| window.score >= 60.0;
        is_sure(other)
            .cmp(&is_sure(one))
            .then_with(|| rank(other).total_cmp(&rank(one)))
            .then_with(|| one.0.cmp(&other.0))
    });
    let mut out: Vec<Way> = Vec::new();
    for (name, window) in order {
        let why = format!("{name}: {}", window.why);
        let fits = |way: &&mut Way| {
            window.score >= 60.0
                && way.score >= 60.0
                && way.window.as_ref().is_some_and(|parts| {
                    !parts
                        .iter()
                        .any(|one| window.parts.iter().any(|other| clash(one, other)))
                })
        };
        if let Some(way) = out.iter_mut().find(fits) {
            way.window.get_or_insert_default().extend(window.parts);
            if way.score.total_cmp(&window.score) == Ordering::Less {
                way.score = window.score;
            }
            way.with.push(name);
            way.why.push(why);
        } else {
            out.push(Way {
                rule: window.rule,
                score: window.score,
                of: name.clone(),
                window: Some(window.parts),
                with: vec![name],
                why: vec![why],
                ..Way::default()
            });
        }
    }
    out
}
