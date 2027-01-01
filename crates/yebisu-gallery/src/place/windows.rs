//! The windows made for an entry: one for all places of its mods where they fit
//! together, with Herdr's own changed mods and the helpers that have to run.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use serde_json::Value;

use super::{
    docs::{flow, from_docs},
    files::below,
    json::{self, text},
    layout::Part,
    names::piece,
    plan::Way,
    roles::{companions, role_props, waits_in_panel},
    spot::{Found, Home, Subject, clone_parts, in_window, view_px, wanted_id},
    text::{self, Pattern, head, literal, patterns},
    ways::{COMMAND, Entry, palette},
    window::clash,
};

/// Ids of Herdr's own window.
pub const MAIN_IDS: [&str; 12] = [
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

/// The rule of a window that only keeps helpers running.
const HELPERS: &str = "needs";

patterns! {
    DRIVES_PANEL = r#"layout\.select["'`]\s*,\s*\{[^}]*panel-body"#;
    READS = r#"\bshared\(\s*["'`]([\w.:-]+)"#;
    WRITES = r#"\bsetShared\(\s*["'`]([\w.:-]+)"#;
    GLOBAL = r"globalThis\.(\w+)";
}

/// Gives the parts their ids and the last corrections.
pub(super) fn settle(
    entry: &Entry<'_>,
    found: &mut BTreeMap<String, Found>,
    ways: &[Way],
    notes: &mut Vec<String>,
) {
    let names: Vec<String> = found.keys().cloned().collect();
    for name in names {
        let Some(mut window) = found.remove(&name) else {
            continue;
        };
        let has_id = |id: &str, parts: &[Part]| {
            let mut parts = parts.iter();
            parts.any(|part| {
                part.id.as_deref() == Some(id) || part.around.iter().any(|around| around == id)
            })
        };
        let is_alone = found.is_empty();
        let is_taken = |id: &str| found.values().any(|other| has_id(id, &other.parts));
        settle_one(entry, &name, &mut window, is_alone, &is_taken, &has_id);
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
        settle_views(entry, &name, &mut window.parts);
        found.insert(name, window);
    }
}

fn settle_one(
    entry: &Entry<'_>,
    name: &str,
    window: &mut Found,
    is_alone: bool,
    is_taken: &dyn Fn(&str) -> bool,
    has_id: &dyn Fn(&str, &[Part]) -> bool,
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
    // Its own menu entry or key shows and hides a block by this name: the block, or
    // a column around it, gets the name.
    let menu = about.into_iter().flat_map(palette);
    let keys = entry.draft.plan.keys.values().flat_map(json::Dict::values);
    let shown = menu.chain(keys).filter_map(|action| {
        let is_toggle = matches!(
            text(action, "command"),
            Some("layout.toggle" | "layout.show")
        );
        let id = action.pointer("/args/id").and_then(Value::as_str);
        id.filter(|_| is_toggle)
    });
    let mut shown =
        shown.filter(|id| !MAIN_IDS.contains(id) && !is_taken(id) && !has_id(id, &window.parts));
    let Some(id) = shown.next().map(str::to_owned) else {
        return;
    };
    let sides = ["right", "left", "bottom", "side-extra", "top"];
    let size = |part: &Part| part.px.unwrap_or_default();
    let parts = window.parts.iter_mut();
    let big = parts
        .filter(|part| sides.contains(&part.at))
        .rev()
        .max_by(|one, other| size(one).total_cmp(&size(other)));
    if let Some(big) = big.filter(|_| entry.is_lead(name) || is_alone) {
        if big.id.is_some() {
            big.around = vec![id];
        } else {
            big.id = Some(id);
        }
    }
}

/// Mods with several views, and those that live in Herdr's panel stack.
fn settle_views(entry: &Entry<'_>, name: &str, parts: &mut Vec<Part>) {
    let script = entry.draft.script(name);
    let docs = entry.draft.docs.as_str();
    let about = entry.draft.plan.mods.get(name).map(|of| &of.about);
    let own_px = about.and_then(view_px).unwrap_or(368.0);
    let has_props = |part: &Part| part.props.as_ref().is_some_and(|props| !props.is_empty());
    let is_at = |parts: &[Part], spots: &[&str]| parts.iter().any(|part| spots.contains(&part.at));
    let is_spaces = parts
        .iter()
        .any(|part| part.at == "spaces" && !has_props(part));
    if is_spaces && !is_at(parts, &["agents", "lists", "side-foot"]) {
        let others = companions(docs, script).into_iter();
        parts.extend(others.map(|part| Part {
            of: name.to_owned(),
            ..part
        }));
    }
    for part in parts.iter_mut().filter(|part| !has_props(part)) {
        if let Some(props) = role_props(docs, script, part.at) {
            part.props = Some(props);
        }
    }
    // Its code works only while the panel stack shows this child.
    if let Some(waits) = waits_in_panel(script) {
        let sides = ["right", "left", "bottom", "panel", "side-extra"];
        let rank = |part: &Part| {
            let is_named = part.id.as_ref() == Some(&waits);
            (is_named, part.at == "panel", part.px.unwrap_or_default())
        };
        let big = parts
            .iter_mut()
            .filter(|part| sides.contains(&part.at))
            .rev()
            .max_by(|one, other| {
                let (one, other) = (rank(one), rank(other));
                let order = (one.0, one.1).cmp(&(other.0, other.1));
                order.then_with(|| one.2.total_cmp(&other.2))
            });
        if let Some(big) = big {
            let px = big.px.filter(|px| *px != 0.0).unwrap_or(own_px);
            (big.at, big.px, big.waits) = ("panel", Some(px.max(320.0)), true);
            big.id = Some(waits);
            big.around.clear();
        }
    }
    // Only a mod that works the panel stack itself lives in it: Herdr's tab bar
    // hides strange panels when the space changes.
    let works_it = DRIVES_PANEL.is_in(script) && is_at(parts, &["tabs-beside"]);
    for part in parts.iter_mut().filter(|part| part.at == "panel") {
        if !std::mem::take(&mut part.waits) && !works_it {
            part.at = "right";
            part.px = Some(part.px.filter(|px| *px != 0.0).unwrap_or(own_px));
        }
    }
}

fn parts_of(way: &Way) -> &[Part] {
    way.window.as_deref().unwrap_or_default()
}

fn clashes(one: &[Part], other: &[Part]) -> bool {
    one.iter()
        .any(|one| other.iter().any(|other| clash(one, other)))
}

/// One window for all places, a second one only for mods that want the same
/// spot.
pub(super) fn windows(entry: &Entry<'_>, found: BTreeMap<String, Found>) -> Vec<Way> {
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
            window.score >= 60.0 && way.score >= 60.0 && !clashes(parts_of(way), &window.parts)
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
    add_copies(entry, &mut out);
    out
}

/// Herdr's own mods that the entry changes stand where they always do.
fn add_copies(entry: &Entry<'_>, windows: &mut Vec<Way>) {
    for (name, of) in &entry.draft.plan.mods {
        let Some(copied) = of.copy_of.as_ref().filter(|copied| piece(copied).is_some()) else {
            continue;
        };
        let parts = clone_parts(copied, &of.about, entry.draft.script(name)).into_iter();
        let parts: Vec<Part> = parts
            .map(|part| Part {
                of: name.clone(),
                ..part
            })
            .collect();
        let why = format!("{name}: {}", of.needed.as_deref().unwrap_or_default());
        let mut fitting = windows.iter_mut();
        let fitting = fitting.find(|way| way.score >= 60.0 && !clashes(parts_of(way), &parts));
        if let Some(way) = fitting {
            way.window.get_or_insert_default().extend(parts);
            way.why.push(why);
            continue;
        }
        let is_taken = |part: &Part| {
            let mut others = windows.iter().flat_map(parts_of);
            others.any(|other| other.at == part.at)
        };
        if !parts.iter().any(is_taken) {
            let way = Way {
                rule: "6 patch",
                score: 91.0,
                of: name.clone(),
                window: Some(parts),
                with: vec![name.clone()],
                why: vec![why],
                ..Way::default()
            };
            windows.insert(0, way);
        }
    }
}

fn names_of(pattern: &Pattern, script: &str) -> BTreeSet<String> {
    let all = pattern.all(script);
    all.iter().map(|one| one.text(1).to_owned()).collect()
}

/// Whether this code uses what the other one keeps up while it runs: a shared
/// value, a global, its commands.
fn talks(script: &str, other: &str, name: &str) -> bool {
    let meet =
        |one: &Pattern, two: &Pattern| !names_of(one, script).is_disjoint(&names_of(two, other));
    if meet(&READS, &WRITES) || meet(&WRITES, &READS) {
        return true;
    }
    let is_word = |c: &char| c.is_alphanumeric() || *c == '_';
    let start: String = name
        .to_lowercase()
        .chars()
        .filter(is_word)
        .take(8)
        .collect();
    let mut globals = names_of(&GLOBAL, script);
    globals.retain(|name| name.to_lowercase().trim_matches('_').starts_with(&start));
    if !globals.is_disjoint(&names_of(&GLOBAL, other)) {
        return true;
    }
    let command = format!(r#"["'`]{}\.[a-z][\w-]*["'`]"#, literal(name));
    other.contains("nextCommand") && Pattern::new(command).is_in(script)
}

/// Where the mods it needs have to run while it is used: small blocks their own
/// documents ask for. Never a large one.
fn support(entry: &Entry<'_>) -> Vec<Part> {
    let draft = entry.draft;
    let mut out = Vec::new();
    for (name, of) in &draft.plan.mods {
        let is_helper = of.needed.is_some()
            && of.copy_of.is_none()
            && of.has_view
            && !draft.of_the_set.contains(name);
        let script = draft.script(name);
        let mut own = draft.own.iter();
        if !is_helper || !own.any(|own| talks(draft.script(own), script, name)) {
            continue;
        }
        let files = ["RECIPE.md", "README.md"];
        let has_docs =
            |folder: &&std::path::Path| files.iter().any(|file| folder.join(file).is_file());
        let above = of.folder.ancestors().skip(1);
        let mut above = above.take_while(|folder| *folder != of.root);
        let at = above.find(has_docs).unwrap_or(&of.root);
        let docs = files
            .iter()
            .filter_map(|file| text::read_doc(&at.join(file)));
        let mut docs = docs.collect::<Vec<_>>().join("\n");
        if at == of.root && draft.reader.folders(&of.root).len() > 3 {
            // The documents of a whole set.
            let flow = flow(&docs);
            let lines = flow.split('\n').filter(|line| line.contains(name.as_str()));
            docs = lines.collect::<Vec<_>>().join("\n");
        }
        let names = BTreeSet::from([name.clone()]);
        let mut hints = from_docs(&docs, &names, &BTreeMap::new(), &BTreeMap::new());
        let subject = Subject {
            name,
            about: &of.about,
            script,
            docs: &docs,
            snippet: hints.remove(name).unwrap_or_default(),
            is_lead: true,
            is_alone: true,
        };
        let home = Home {
            reader: &draft.reader,
            root: &of.root,
            path: &below(at, &of.root),
        };
        let found = in_window(&subject, &home, &draft.planner.shipped.prints);
        let parts = found
            .filter(|found| found.score >= 80.0)
            .map(|found| found.parts);
        let is_small = |part: &Part| {
            part.at == "watch"
                || ["bottom", "tabs-beside"].contains(&part.at)
                    && part.px.unwrap_or_default() <= 140.0
        };
        let Some(mut part) = parts.into_iter().flatten().find(is_small) else {
            continue;
        };
        name.clone_into(&mut part.of);
        let tall = part.px.filter(|px| *px > 40.0);
        if part.at == "bottom" && part.wide.is_none_or(|wide| wide == 0.0) && tall.is_some() {
            (part.wide, part.px) = (tall, Some(28.0));
        }
        out.push(part);
    }
    out
}

/// Adds the helpers to the windows, and says which window a way needs behind it.
/// Returns what the person is told.
pub(super) fn with_helpers(
    entry: &Entry<'_>,
    mut windows: Vec<Way>,
    ways: &mut Vec<Way>,
) -> (Vec<Way>, Vec<String>) {
    let mut notes = Vec::new();
    let runs = support(entry);
    if let Some(first) = runs.first() {
        if !windows.iter().any(|way| way.score >= 60.0) {
            windows.push(Way {
                rule: HELPERS,
                score: 45.0,
                of: first.of.clone(),
                window: Some(Vec::new()),
                ..Way::default()
            });
        }
        let has_room = |way: &&mut Way| way.score >= 60.0 || way.rule == HELPERS;
        let why: Vec<String> = runs
            .iter()
            .map(|part| format!("{} has to run for it", part.of))
            .collect();
        let mut behind = None;
        for way in windows.iter_mut().filter(has_room) {
            let fits = |run: &&Part| !parts_of(way).iter().any(|part| clash(run, part));
            let runs: Vec<Part> = runs.iter().filter(fits).cloned().collect();
            way.window.get_or_insert_default().extend(runs);
            way.why.push(why.join("; "));
            behind.get_or_insert_with(|| (way.of.clone(), way.rule));
        }
        // That window first, then the dialog.
        for way in ways.iter_mut() {
            if way.open.as_deref() == Some("mod.open") {
                way.behind.clone_from(&behind);
            }
        }
        let mut names: Vec<&str> = Vec::new();
        for part in &runs {
            if !names.contains(&part.of.as_str()) {
                names.push(&part.of);
            }
        }
        notes.push(format!(
            "{} runs in a block of the layout made for it; its dialogs need that layout",
            names.join(", ")
        ));
    }
    let shown: BTreeSet<&str> = windows
        .iter()
        .flat_map(parts_of)
        .map(|part| part.of.as_str())
        .collect();
    let is_dialog = |way: &&Way| {
        let open = way.open.as_deref();
        matches!(open, Some("mod.open" | "pane.split" | "tab.new"))
            && !shown.contains(way.of.as_str())
    };
    let dialogs: BTreeSet<String> = ways
        .iter()
        .filter(is_dialog)
        .map(|way| way.of.clone())
        .collect();
    for way in ways.iter_mut() {
        let open = way.open.as_deref();
        let is_node = matches!(
            open,
            Some("layout.toggle" | "layout.show" | "layout.select")
        );
        if way.rule != COMMAND && !is_node {
            continue;
        }
        let mut windows = windows.iter();
        let window = windows.find(|other| parts_of(other).iter().any(|part| part.of == way.of));
        if let Some(window) = window {
            way.behind = Some((window.of.clone(), window.rule));
        }
    }
    // A mod's commands are known only while it is on the screen.
    let is_asleep = |way: &Way| way.rule == COMMAND && dialogs.contains(&way.of);
    let asleep: BTreeSet<String> = ways
        .iter()
        .filter(|way| is_asleep(way))
        .filter_map(|way| way.open.clone())
        .collect();
    if !asleep.is_empty() {
        ways.retain(|way| !is_asleep(way));
        let asleep: Vec<String> = asleep.into_iter().collect();
        let note = format!(
            "commands that work while it is open: {}",
            head(&asleep.join(", "), 300)
        );
        notes.push(note);
    }
    (windows, notes)
}
