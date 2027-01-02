//! Files of an entry beside its mods that its code starts or reads from Herdr's folder: a
//! folder `bin`, a helper, a library, and Herdr's list of programs with its pictures. Who
//! copies an entry by hand copies these too. Each becomes a step, so the card names it, the
//! approval covers it and it goes with the entry.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use serde_json::Value;
use yebisu_gallery::{
    place::{
        Plan,
        files::names,
        json,
        text::{Pattern, tail},
    },
    setup::{Place, Setup, Step, Work, settings::app_home::is_document},
    tree::{Room, Tree},
};

/// The longest text that is looked at, and all of them together.
const MOST_BYTES: u64 = 2 << 20;
const MOST_TEXT: usize = 64 << 20;
/// How often what came in can ask for more.
const MOST_ROUNDS: usize = 3;
/// What goes its own way into Herdr's folder, never does, or is Herdr's own there.
const OTHERS: [&str; 20] = [
    "AGENTS.md",
    "CLAUDE.md",
    "docs",
    "examples",
    "gpui-kit.d.ts",
    "herdr.d.ts",
    "jsconfig.json",
    "keys.json",
    "layouts",
    "mods",
    "node_modules",
    "package.json",
    "programs.json",
    "screenshots",
    "settings.json",
    "shared.json",
    "target",
    "test",
    "tests",
    "themes",
];
/// Herdr's list of programs. It comes as a whole, and adds to the one of the person.
const PROGRAMS: &str = "programs.json";
/// What the author set in Herdr, and what the mods saved there. Nobody asked for that.
const OF_THE_AUTHOR: [&str; 2] = ["settings.json", "shared.json"];
/// What a folder has that is an entry of its own.
const OF_AN_ENTRY: [&str; 5] = ["RECIPE.md", "layouts", "mod.json", "mods", "recipe.md"];

/// How Herdr's folder is asked for.
const MARKS: [&str; 5] = [
    "herdr-app",
    "appHome()",
    "AppHome()",
    "app_home()",
    "HERDR_APP_HOME",
];
/// An expression for it, and what stands between that and a path in it.
const FOLDER: &str = r#"(?:(?i:config\w*)["'`)}\]]*\s*[,+/]\s*["'`]?/?herdr-app|\b(?:\w+A|a)ppHome\(\)|\bapp_home\(\)|\bHERDR_APP_HOME\b)"#;
const BETWEEN: &str = r#"["'`})\]]*(?:/|\s*[,+/]\s*["'`]/?)"#;
const PATH: &str = r#"([\w@.-]+(?:/[\w@.-]+)*)(?:["'`]\s*[,/]\s*["'`]([\w@.-]+))?"#;
/// Characters around such a place that are looked at. A line can have all of a mod in it.
const NEAR: usize = 250;

static NAMED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(format!("{FOLDER}{BETWEEN}{PATH}")));
/// `const APP = process.env.HERDR_APP_HOME || …`, before and after the folder.
static CALLED: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"\b(\w+)\s*:?=(?:[^=;>](?:[^;=]|=>)*)?$"));
static ENDS: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"^(?:[^/\w.-]|$)"));
static IN_IT: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(format!(r"^(?:\(\))?{BETWEEN}{PATH}")));

fn head(text: &str, count: usize) -> &str {
    let end = text.char_indices().nth(count);
    end.map_or(text, |(end, _)| &text[..end])
}

/// The paths in Herdr's folder that a text names, but for lines that are only said.
fn paths_in(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut add = |path: &str, next: Option<&str>| {
        out.insert(path.to_owned());
        out.extend(next.map(|next| format!("{path}/{next}")));
    };
    let is_code = |line: &&str| {
        let line = line.trim_start();
        !["//", "#", "*", "/*", "--", "<!--"]
            .iter()
            .any(|start| line.starts_with(start))
    };
    // What code calls the folder, to find the paths that it puts together with that.
    let mut names = BTreeSet::new();
    for line in text.lines().filter(is_code) {
        for (at, mark) in MARKS.iter().flat_map(|mark| line.match_indices(mark)) {
            let (before, after) = (tail(&line[..at], NEAR), &line[at + mark.len()..]);
            let near = &line[at - before.len()..at + mark.len() + head(after, NEAR).len()];
            for one in NAMED.all(near) {
                add(one.text(1), one.get(2));
            }
            if ENDS.is_in(after) || after.starts_with("()") {
                names.extend(CALLED.groups(before).map(|one| one.text(1)));
            }
        }
    }
    names.retain(|name| name.len() > 1);
    if names.is_empty() {
        return out;
    }
    let is_part = |c: char| c.is_alphanumeric() || c == '_';
    for line in text.lines().filter(is_code) {
        for (at, name) in names.iter().flat_map(|name| line.match_indices(*name)) {
            if !line[..at].ends_with(is_part)
                && let Some(one) = IN_IT.groups(head(&line[at + name.len()..], NEAR))
            {
                add(one.text(1), one.get(2));
            }
        }
    }
    out
}

/// The texts of what an entry installs, and of what its steps put into Herdr's folder.
fn texts(plan: &Plan, setup: &Setup, root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for of in plan.mods.values() {
        let files = of.files.files().iter();
        out.extend(
            files
                .filter(|file| !is_document(&file.below))
                .filter_map(|file| text(&file.path)),
        );
        out.extend(of.changed().values().map(|text| (*text).to_owned()));
    }
    out.extend(plan.beside.values().filter_map(|path| text(path)));
    let values = plan
        .layouts
        .values()
        .chain(plan.keys.values().flat_map(|keys| keys.values()));
    out.extend(values.flat_map(strings));
    for step in &setup.steps {
        match &step.work {
            Work::Copy {
                from: Place::Repository(path),
                ..
            } => out.extend(below(&root.join(path), root)),
            Work::Setting(setting) => out.extend(strings(&setting.value)),
            _ => {}
        }
    }
    out
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.replace("@app@", ".config/herdr-app")],
        Value::Array(all) => all.iter().flat_map(strings).collect(),
        Value::Object(all) => all.values().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

fn text(path: &Path) -> Option<String> {
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > MOST_BYTES {
        return None;
    }
    String::from_utf8(std::fs::read(path).ok()?).ok()
}

/// The texts of a file or of all in a folder.
fn below(path: &Path, root: &Path) -> Vec<String> {
    if !path.is_dir() {
        return text(path).into_iter().collect();
    }
    let tree = Tree::list(path, root, &mut Room::default()).unwrap_or_default();
    let files = tree.files().iter().filter(|file| !is_document(&file.below));
    files.filter_map(|file| text(&file.path)).collect()
}

/// Herdr's list of programs beside the mods, unless a script of the entry sees to it.
fn programs(plan: &Plan, setup: &Setup, root: &Path) -> Option<Value> {
    let path = plan.base.join(PROGRAMS);
    let list = json::load(&path)?;
    let is_list = list.get("programs").is_some_and(Value::is_object);
    let is_seen_to = setup.steps.iter().any(|step| match &step.work {
        Work::Run {
            script,
            folder: Place::Repository(folder),
            ..
        } => {
            let folder = root.join(folder);
            let words = script.split_whitespace();
            let mut files = words.filter_map(|word| text(&folder.join(word.trim_matches('\''))));
            files.any(|text| text.contains(PROGRAMS))
        }
        _ => false,
    });
    (is_list && !is_seen_to).then_some(list)
}

/// What lies beside the mods as in Herdr's folder and does not come, with the reason.
pub(super) fn left_out(plan: &Plan) -> Vec<String> {
    let all = OF_THE_AUTHOR.iter();
    let all = all.filter(|name| json::load_dict(&plan.base.join(name)).is_some());
    all.map(|name| {
        format!("{name}: has what its author set in Herdr, and does not take the place of yours")
    })
    .collect()
}

/// The steps that bring them. `root` has the files of the repository.
pub(super) fn steps(plan: &Plan, setup: &Setup, root: &Path) -> Vec<Step> {
    let mut folders: Vec<PathBuf> = vec![plan.base.clone()];
    if plan.base != root {
        folders.push(root.to_owned());
    }
    // What comes into Herdr's folder anyway.
    let mut comes: BTreeSet<String> = plan.assets.keys().cloned().collect();
    comes.extend(setup.steps.iter().filter_map(|step| match &step.work {
        Work::Copy {
            to: Place::App(path),
            ..
        } => Some(path.trim_end_matches('/').to_owned()),
        _ => None,
    }));
    let has = |comes: &BTreeSet<String>, path: &str| {
        let mut above = Path::new(path).ancestors().filter_map(Path::to_str);
        above.any(|above| comes.contains(above))
    };
    let mut out = Vec::new();
    let mut new = texts(plan, setup, root);
    let list = programs(plan, setup, root).filter(|_| !has(&comes, PROGRAMS));
    if let Some(list) = &list
        && let Ok(own) = plan.base.join(PROGRAMS).strip_prefix(root)
    {
        // Its pictures have their places in Herdr's folder.
        let all = strings(list).into_iter();
        let all = all.filter(|one| one.contains('/') && !one.starts_with(['/', '~']));
        new.extend(all.map(|one| format!("\"~/.config/herdr-app/{one}\"")));
        comes.insert(PROGRAMS.to_owned());
        out.push(Step {
            title: format!("Put {} at Herdr's folder/{PROGRAMS}", own.display()),
            why: "It is Herdr's list of programs, and adds to yours what that has not.".to_owned(),
            work: Work::Copy {
                from: Place::Repository(own.to_string_lossy().into_owned()),
                to: Place::App(PROGRAMS.to_owned()),
            },
        });
    }
    let mut length = 0;
    for _ in 0..MOST_ROUNDS {
        let mut named = BTreeSet::new();
        for text in &new {
            length += text.len();
            if length < MOST_TEXT {
                named.append(&mut paths_in(text));
            }
        }
        new = Vec::new();
        for path in named {
            let path = path.trim_end_matches('/');
            let top = path.split('/').next().unwrap_or_default();
            let is_odd = top.starts_with('.')
                || path.split('/').any(|part| part == "..")
                || ["build", "bundle", "install", "setup", "uninstall"]
                    .iter()
                    .any(|name| path.split('.').next() == Some(name));
            if is_odd || OTHERS.contains(&top) || is_document(Path::new(path)) || has(&comes, path)
            {
                continue;
            }
            let has_it = |folder: &&PathBuf| {
                let is_entry = || {
                    let mut names = OF_AN_ENTRY.iter();
                    names.any(|name| folder.join(top).join(name).exists())
                };
                let path = folder.join(path);
                // Of the whole repository only what is named to the file.
                let is_it = path.is_file() || **folder == plan.base && path.is_dir();
                is_it && !is_entry()
            };
            let Some(folder) = folders.iter().find(has_it) else {
                continue;
            };
            let from = folder.join(top);
            // A file with the same name as one that comes: only that one is missing.
            let (from, to) = match names(&from)
                .iter()
                .any(|name| comes.contains(&format!("{top}/{name}")))
            {
                true => (folder.join(path), path),
                false => (from, top),
            };
            let Ok(own) = from.strip_prefix(root) else {
                continue;
            };
            new.append(&mut below(&from, root));
            comes.insert(to.to_owned());
            out.push(Step {
                title: format!("Put {} at Herdr's folder/{to}", own.display()),
                why: format!("The entry looks for {path} there."),
                work: Work::Copy {
                    from: Place::Repository(own.to_string_lossy().into_owned()),
                    to: Place::App(to.to_owned()),
                },
            });
        }
        if new.is_empty() {
            break;
        }
    }
    out
}

#[cfg(test)]
#[path = "needed_tests.rs"]
mod tests;
