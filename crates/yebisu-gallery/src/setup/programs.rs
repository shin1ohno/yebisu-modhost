//! Programs that an entry's code starts and its own repository can build, packages
//! its helpers import, and install scripts that lie beside its files.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{Entry, Place};
use crate::place::{
    files::{below, names, walk},
    json,
    text::{self, Pattern, head, literal, patterns, tail},
};

patterns! {
    INSTALLER = r"^(install|setup|bootstrap)(\.(sh|bash|py|mjs|cjs|js))?$";
    PICTURE = r"(?i)\.(svg|png|jpe?g|gif|webp|avif|ico|icns|mp3|wav|ogg|aiff|mp4|webm|ttf|otf|woff2?|pdf|riv|glb)$";
    COMMENT = r"(?m)^\s*(//|\*).*$";
    OF_HERDR = r#"from\s*["'](?:herdr|gpui-kit|gpui-base)["']"#;
    OF_NODE = r#"\brequire\(|["']node:|process\.(?:argv|env|stdout|stdin)|^#!.*\bnode"#;
    PACKAGE = r#"(?:\brequire\(\s*|(?:^|[;\n}])\s*(?:import|export)\b[^'"`;()]*?(?:from\s*)?)["']((?:@[\w.-]+/)?[a-zA-Z][\w.-]*)(?:/[^"']*)?["']"#;
    TRIES = r"try\s*\{[^{}]{0,120}$";
    VERSION = r"\A[\w.^~<>=* |-]+\z";
    BIN = r#"\[\[bin\]\][^\[]*?name\s*=\s*"([^"]+)""#;
    CRATE = r#"\[package\][^\[]*?name\s*=\s*"([^"]+)""#;
    MODULE = r"(?m)^module\s+(\S+)";
    MAIN = r"(?m)^package main";
    IN_BIN = r#"([\w}.-]+)/bin/([\w-]+)["'`$]"#;
}

const SKIPPED: [&str; 10] = [
    "node_modules",
    ".git",
    "target",
    "dist-test",
    "__pycache__",
    ".github",
    "tests",
    "test",
    "fixtures",
    ".venv",
];
/// Where code stands that can start a program.
pub const SOURCES: [&str; 8] = [".js", ".mjs", ".cjs", ".ts", ".sh", ".bash", ".py", ".json"];
/// Too common to be taken for a program's name.
const GENERIC: [&str; 16] = [
    "helper", "main", "cli", "app", "server", "tool", "tools", "client", "daemon", "worker",
    "test", "bridge", "demo", "example", "xtask", "build",
];
const MOST_FILES: usize = 20_000;
/// Modules that node has itself.
const BUILT_IN: &str = "assert async_hooks buffer child_process cluster console constants crypto dgram diagnostics_channel dns domain events fs http http2 https inspector module net os path perf_hooks process punycode querystring readline repl stream string_decoder sys timers tls trace_events tty url util v8 vm wasi worker_threads zlib bun electron";

/// Every file of a repository.
pub fn files_of(root: &Path) -> BTreeSet<String> {
    let keep = |_: &Path, name: &str| ![".git", "node_modules"].contains(&name);
    let all = walk(root, &keep).into_iter().flat_map(|part| {
        let path = part.path;
        part.files.into_iter().map(move |name| path.join(name))
    });
    all.take(5 * MOST_FILES)
        .map(|path| below(&path, root))
        .collect()
}

/// The files of a folder, without pictures, sounds and fonts.
pub fn tree(folder: &Path, depth: usize) -> Vec<PathBuf> {
    let keep = |above: &Path, name: &str| {
        let deep = above
            .strip_prefix(folder)
            .map_or(0, |path| path.iter().count());
        !SKIPPED.contains(&name) && deep < depth && !above.join(name).is_symlink()
    };
    let all = walk(folder, &keep).into_iter().flat_map(|part| {
        let path = part.path;
        let files = part.files.into_iter().filter(|name| !PICTURE.is_in(name));
        files.map(move |name| path.join(name))
    });
    all.take(MOST_FILES).collect()
}

fn has_end(path: &Path, ends: &[&str]) -> bool {
    let name = path.to_string_lossy();
    ends.iter().any(|end| name.ends_with(end))
}

/// All code of some folders.
pub fn texts(folders: &[PathBuf], ends: &[&str]) -> String {
    let files = folders.iter().flat_map(|folder| tree(folder, 6));
    let files = files.filter(|file| has_end(file, ends));
    let texts: Vec<String> = files
        .filter_map(|file| text::read(&file))
        .map(|text| head(&text, 400_000).to_owned())
        .collect();
    texts.join("\n")
}

/// Install scripts where authors have them, that the documents need not name.
pub fn installers(entry: &Entry<'_>) -> Vec<Place> {
    let mut out = Vec::new();
    let mut add = |folder: &Path, make: &dyn Fn(String) -> Place| {
        for name in names(folder) {
            if INSTALLER.is_in(&name) && folder.join(&name).is_file() {
                out.push(make(name));
            }
        }
    };
    let root = entry.root;
    for folder in ["", "scripts", "tools", "bin"] {
        let folder = entry.base.join(folder);
        add(&folder, &|name| {
            Place::Repository(below(&folder.join(name), root))
        });
    }
    for folder in ["", "scripts"].iter().filter(|_| !entry.path.is_empty()) {
        let folder = root.join(folder);
        add(&folder, &|name| {
            Place::Repository(below(&folder.join(name), root))
        });
    }
    for (name, folder) in entry.own.iter().chain(&entry.guests) {
        for part in ["", "bin", "scripts"] {
            add(&folder.join(part), &|file| {
                let path = Path::new(part).join(file);
                Place::Mod(name.clone(), path.to_string_lossy().into_owned())
            });
        }
    }
    let mut seen = BTreeSet::new();
    out.retain(|place| seen.insert(place.clone()));
    out
}

/// A folder with a package.json whose packages nobody brought.
pub struct Packages {
    pub place: Place,
    pub names: Vec<String>,
    /// With versions, where they are not those of a package.json beside them.
    pub exact: Option<Vec<String>>,
}

fn dependencies(path: &Path, key: &str) -> Vec<(String, Value)> {
    let dict = json::load_dict(path).unwrap_or_default();
    let all = dict.get(key).and_then(Value::as_object);
    all.into_iter()
        .flatten()
        .map(|(name, version)| (name.clone(), version.clone()))
        .collect()
}

pub fn packages(entry: &Entry<'_>) -> Vec<Packages> {
    let mut out = Vec::new();
    for (name, folder) in entry.own.iter().chain(&entry.guests) {
        let mut has_own = false;
        for file in tree(folder, 4) {
            let at = file.parent().unwrap_or(folder);
            let wanted = dependencies(&file, "dependencies");
            let is_package = file.file_name().is_some_and(|name| name == "package.json");
            if !is_package || wanted.is_empty() || at.join("node_modules").is_dir() {
                continue;
            }
            has_own = true;
            out.push(Packages {
                place: Place::Mod(name.clone(), below(at, folder)),
                names: wanted.into_iter().map(|(name, _)| name).collect(),
                exact: None,
            });
        }
        if has_own || entry.guests.contains_key(name) {
            continue;
        }
        let exact = bare_imports(entry, folder);
        if !exact.is_empty() {
            out.push(Packages {
                place: Place::Mod(name.clone(), String::new()),
                names: exact.keys().cloned().collect(),
                exact: Some(
                    exact
                        .into_iter()
                        .map(|(name, at)| format!("{name}@{at}"))
                        .collect(),
                ),
            });
        }
    }
    out
}

/// Packages that a helper of the mod, run by node, asks for and nobody put beside it.
/// Only what the author's own package.json declares: a name guessed from code could be
/// anybody's package.
fn bare_imports(entry: &Entry<'_>, folder: &Path) -> BTreeMap<String, String> {
    let mut wanted = BTreeSet::new();
    for file in tree(folder, 6) {
        let name = file.to_string_lossy();
        if !has_end(&file, &[".cjs", ".mjs", ".js"]) || name.contains(".test.") {
            continue;
        }
        let code = text::read(&file).unwrap_or_default();
        let code = COMMENT.replace(&code, |_| String::new());
        if OF_HERDR.is_in(&code) || !(name.ends_with(".cjs") || OF_NODE.is_in(&code)) {
            continue;
        }
        for groups in PACKAGE.all(&code) {
            let package = groups.text(1);
            let before = tail(&code[..groups.all().start], 160);
            let is_built_in = BUILT_IN.split(' ').any(|name| name == package);
            let above = file
                .ancestors()
                .take_while(|above| above.starts_with(folder));
            let mut above = above.skip(1);
            let is_there = above.any(|above| above.join("node_modules").join(package).is_dir());
            if !is_built_in && !TRIES.is_in(before) && !is_there {
                wanted.insert(package.to_owned());
            }
        }
    }
    let mut said: BTreeMap<String, String> = BTreeMap::new();
    for file in [
        entry.base.join("package.json"),
        entry.root.join("package.json"),
    ] {
        for key in ["dependencies", "optionalDependencies", "devDependencies"] {
            for (name, version) in dependencies(&file, key) {
                let version = version.as_str().unwrap_or_default();
                if VERSION.is_in(version) && !version.contains("workspace") {
                    said.entry(name).or_insert_with(|| version.to_owned());
                }
            }
        }
    }
    said.retain(|name, _| wanted.contains(name));
    said
}

/// requirements.txt files of the entry and of its mods.
pub fn requirements(entry: &Entry<'_>) -> Vec<Place> {
    let is_wanted = |file: &PathBuf| {
        file.file_name()
            .is_some_and(|name| name == "requirements.txt")
            && text::read(file).is_some_and(|text| !text.trim().is_empty())
    };
    let base = tree(&entry.base, 3).into_iter().filter(is_wanted);
    let base = base.map(|file| Place::Repository(below(&file, entry.root)));
    let mut out: Vec<Place> = base.collect();
    for (name, folder) in &entry.guests {
        let files = tree(folder, 3).into_iter().filter(is_wanted);
        out.extend(files.map(|file| Place::Mod(name.clone(), below(&file, folder))));
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Cargo,
    Go,
}

/// A program that a repository can build.
pub struct Build {
    pub name: String,
    pub tool: Tool,
    /// The folder with its Cargo.toml or go.mod.
    pub folder: PathBuf,
    /// For Go, the package in it.
    pub package: String,
}

/// Programs the code starts by name, or the documents say they build, and that this
/// repository can build. `mods` are the folders of its mods.
pub fn builds(root: &Path, code: &str, words: &str, mods: &[PathBuf]) -> Vec<Build> {
    let mut out: BTreeMap<String, Build> = BTreeMap::new();
    let is_wanted = |name: &str| {
        let name = literal(name);
        let started = Pattern::new(format!(r#"(?:["'`/ ]){name}(?:["'`]|\s|$)"#));
        let told = Pattern::new(format!(
            r"\.local/bin/{name}\b|\bbuilds?\b[^\n.]{{0,120}}`{name}`"
        ));
        started.is_in(code) || told.is_in(words)
    };
    let is_named = |name: &str| !GENERIC.contains(&name);
    for file in tree(root, 7) {
        let folder = file.parent().unwrap_or(root).to_owned();
        let mut add = |name: &str, tool, package: &str| {
            let build = Build {
                name: name.to_owned(),
                tool,
                folder: folder.clone(),
                package: package.to_owned(),
            };
            out.insert(name.to_owned(), build);
        };
        match file.file_name().and_then(|name| name.to_str()) {
            Some("Cargo.toml") => {
                let about = text::read(&file).unwrap_or_default();
                let bins = BIN.all(&about);
                let mut names: Vec<&str> = bins.iter().map(|one| one.text(1)).collect();
                let package = CRATE.groups(&about);
                if names.is_empty() && folder.join("src/main.rs").is_file() {
                    names.extend(package.as_ref().map(|one| one.text(1)));
                }
                for name in names
                    .into_iter()
                    .filter(|name| is_named(name) && is_wanted(name))
                {
                    add(name, Tool::Cargo, "");
                }
            }
            Some("go.mod") => {
                let programs = go_programs(&file, &folder);
                for (name, package) in &programs {
                    if is_named(name) && is_wanted(name) {
                        add(name, Tool::Go, package);
                    }
                }
                let is_nameless = programs.iter().all(|(name, _)| !is_named(name));
                if let Some((_, package)) = programs.first().filter(|_| is_nameless)
                    && let Some(name) = helper_beside(root, &folder, mods)
                {
                    add(&name, Tool::Go, package);
                }
            }
            _ => {}
        }
    }
    out.into_values().collect()
}

fn go_programs(file: &Path, folder: &Path) -> Vec<(String, String)> {
    let about = text::read(file).unwrap_or_default();
    let commands = names(&folder.join("cmd")).into_iter();
    let mut out: Vec<(String, String)> = Vec::new();
    let is_main = |name: &String| {
        let code = text::read(&folder.join(name));
        name.ends_with(".go") && code.is_some_and(|code| MAIN.is_in(&code))
    };
    if let Some(module) = MODULE.groups(&about)
        && names(folder).iter().any(is_main)
    {
        let name = module.text(1).rsplit('/').next().unwrap_or_default();
        out.push((name.to_owned(), ".".to_owned()));
    }
    out.extend(commands.map(|name| (name.clone(), format!("./cmd/{name}"))));
    out
}

/// A helper whose module has no name of its own: the one program that the mod beside
/// it keeps in its bin folder.
fn helper_beside(root: &Path, folder: &Path, mods: &[PathBuf]) -> Option<String> {
    let above = folder.ancestors().skip(1);
    let mut above = above.take_while(|above| above.starts_with(root));
    let near = above.find_map(|above| {
        let near: Vec<PathBuf> = mods
            .iter()
            .filter(|folder| folder.starts_with(above))
            .cloned()
            .collect();
        (!near.is_empty()).then_some(near)
    })?;
    let code = texts(&near, &SOURCES);
    let named = IN_BIN.all(&code);
    let named: BTreeSet<&str> = named
        .iter()
        // Not the system's.
        .filter(|one| !["usr", "local", "homebrew", "env"].contains(&one.text(1)))
        .map(|one| one.text(2))
        .filter(|name| !GENERIC.contains(name))
        .collect();
    let mut named = named.into_iter();
    match (named.next(), named.next()) {
        (Some(only), None) => Some(only.to_owned()),
        _ => None,
    }
}
