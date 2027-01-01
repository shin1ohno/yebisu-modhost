//! The steps in order, each with its reason.

use std::{collections::BTreeSet, path::Path};

use super::{
    Entry, Place, Setup, Step, Work,
    by_hand::{self, Script},
    people, programs,
    programs::{Build, SOURCES, Tool},
    quoted, settings,
    told::{self, How, Told, name_of},
};
use crate::place::{
    files::below,
    text::{self, Pattern, head, patterns},
};

patterns! {
    COMMENT = r"(?m)^\s*(?:#|//|\*).*$";
    ASKS = r"\bread -[rp]|input\(";
    A_PAGE = r#"defineSettings|from ["'](gpui-|herdr)"#;
    /// Its help has words that the mod itself calls it with, from a switch of its own.
    SWITCH = r"(?mi)^\s*#?\s*(?:usage: )?\S*(?:setup|install|bootstrap)\.\w+ [^\n]*\bon\|off\b";
    /// What it installs is for an agent or for another program.
    NO_PROGRAM = r"^npx .*skills? add|^gh extension";
    ITSELF = r"\s\./?(?:\[[\w,-]+\])?(?:\s|$)|\s--path\b";

    NPM = r"\b(npm (ci|install|i)|pnpm (i|install)|yarn install|bun install)\b";
    PYTHON = r"\b(pip3? install|uv (pip|sync|venv|tool)|-m venv)\b";
    CARGO = r"\bcargo (build|install)\b";
    GO = r"\bgo (build|install)\b";
    MAKE = r#"(?m)^\s*make\b|"make""#;
    APPLE = r"\bswiftc\b|\bswift build|xcodebuild|xcrun";
    DOWNLOAD = r"\b(curl|wget)\b[^\n]*https?:|gh release download|urlretrieve|urlopen";
    LAUNCHD = r"\blaunchctl\b|LaunchAgents";
    SYSTEMD = r"systemctl[^\n]*--user|systemd/user";
    HOOKS = r"\.claude/settings|\.codex/(hooks|config)|hooks\.json";
    OWN_FILES = r#"\.local/bin|\.claude/(?!projects|sessions)|\.codex/(?!sessions)|\.agents/|\.pi/agent/(?!sessions)|\.omp/|["']\.(?:local|claude|codex|agents|pi|omp)["']|/usr/local/bin|\$\{?HOME\}?"?/\.(?!config|cache|local/state|herdr/)\w|\.config/(?:herdr-core|opencode)"#;
    /// A script that only looks for Herdr and the agents.
    LOOKS_FOR = r#"(?m)^.*(?:\bPATH=|\.local["', /]+bin["', /]+(?:herdr|hc|claude|codex|gh|node)\b).*$"#;
    SHARED = r"\b(programs|extensions)\.json";
    PATCHES = r"\bpatch\s+-|git apply|\.patch\b";
    CLONES = r"\bgit clone\b";
}

/// Two are enough: the one the documents name and one of a mod.
const MOST_INSTALLERS: usize = 2;
const MOST_STEPS: usize = 24;

/// What reading a script tells that it does.
fn does(code: &str) -> Vec<&'static str> {
    let kinds: [(&Pattern, &str); 14] = [
        (&NPM, "installs packages with npm"),
        (&PYTHON, "installs Python packages"),
        (&CARGO, "builds with cargo"),
        (&GO, "builds with Go"),
        (&MAKE, "runs make"),
        (&APPLE, "builds with Apple's tools"),
        (&DOWNLOAD, "downloads files"),
        (&LAUNCHD, "starts a service at every login"),
        (&SYSTEMD, "starts a service at every login"),
        (&HOOKS, "changes an agent's settings"),
        (&OWN_FILES, "puts files into your home folder"),
        (&SHARED, "writes Herdr's list of programs"),
        (&PATCHES, "changes files with a patch"),
        (&CLONES, "clones another repository"),
    ];
    let quiet = LOOKS_FOR.replace(code, |_| String::new());
    let mut out: Vec<&str> = Vec::new();
    for (pattern, what) in kinds {
        let is_own_files = std::ptr::eq(pattern, &*OWN_FILES);
        let code = if is_own_files { &quiet } else { code };
        if pattern.is_in(code) && !out.contains(&what) {
            out.push(what);
        }
    }
    out
}

fn only_for_apple(code: &str) -> bool {
    let builds = [&*NPM, &*PYTHON, &*CARGO, &*GO, &*MAKE, &*DOWNLOAD];
    (APPLE.is_in(code) || LAUNCHD.is_in(code))
        && !SYSTEMD.is_in(code)
        && !builds.iter().any(|pattern| pattern.is_in(code))
}

impl Entry<'_> {
    /// A file of a place, if it is one that lies here now.
    fn file(&self, place: &Place) -> Option<std::path::PathBuf> {
        match place {
            Place::Repository(path) => Some(self.root.join(path)),
            Place::Mod(name, path) => {
                let folder = self.own.get(name).or_else(|| self.guests.get(name))?;
                Some(folder.join(path))
            }
            _ => None,
        }
    }

    fn place(&self, path: &Path) -> Place {
        for (name, folder) in &self.guests {
            let root = self
                .plan
                .mods
                .get(name)
                .map(|of| (&of.root, &of.repository));
            if let Some((root, Some(repository))) = root
                && path.starts_with(root)
            {
                return match path.starts_with(folder) {
                    true => Place::Mod(name.clone(), below(path, folder)),
                    false => Place::Other(repository.clone(), below(path, root)),
                };
            }
        }
        Place::Repository(below(path, self.root))
    }
}

/// What makes a script a step, beside that the documents say so.
struct Need {
    /// Files or programs are missing that it may bring.
    is_open: bool,
    /// The repository has several entries, each with documents of its own.
    is_set: bool,
}

fn installer(entry: &Entry<'_>, script: &Script, need: &Need) -> Option<Result<Step, String>> {
    let (Place::Repository(path) | Place::Mod(_, path)) = &script.file else {
        return None;
    };
    let code = text::read(&entry.file(&script.file)?)?;
    let first = code.lines().next().unwrap_or_default().to_owned();
    if A_PAGE.is_in(&code) {
        // A page of the mod that is called setup.js.
        return None;
    }
    let bare = COMMENT.replace(&code, |_| String::new());
    let mut does = does(&bare);
    let name = path.rsplit('/').next().unwrap_or_default();
    let inside = format!("{}/", entry.path);
    let is_repository = matches!(script.file, Place::Repository(_));
    let is_outside = is_repository && !entry.path.is_empty() && !path.starts_with(&inside);
    // It installs every entry of the repository; this one's documents do not ask for it.
    let is_whole_set = is_outside && need.is_set && !script.is_own;
    if is_whole_set && !need.is_open {
        does.retain(|what| {
            ![
                "puts files into your home folder",
                "writes Herdr's list of programs",
            ]
            .contains(what)
        });
    }
    let is_told = script.is_told && !is_whole_set;
    if !is_told && (SWITCH.is_in(&code) || does.is_empty() && !need.is_open) {
        return None;
    }
    if cfg!(not(target_os = "macos")) && only_for_apple(&bare) && !need.is_open {
        return Some(Err(format!("{name}: is for macOS")));
    }
    if ASKS.is_in(&bare) {
        does.push("asks questions, which nobody answers here");
    }
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    let by = match end {
        _ if ["bun", "deno", "zsh"].contains(&script.by.as_str()) => script.by.as_str(),
        "py" => "python3",
        "mjs" | "cjs" | "js" => "node",
        _ => {
            let others = ["zsh", "python3", "node", "bun", "deno"];
            let named = others
                .into_iter()
                .find(|by| first.starts_with("#!") && first.contains(by));
            named.unwrap_or("bash")
        }
    };
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let (folder, file) = match (&script.file, script.is_from_home) {
        (Place::Mod(name, path), true) => {
            (Place::App(String::new()), format!("mods/{name}/{path}"))
        }
        (Place::Mod(name, _), false) => {
            (Place::Mod(name.clone(), folder.to_owned()), file.to_owned())
        }
        _ => (Place::Repository(folder.to_owned()), file.to_owned()),
    };
    let args = script.args.iter().map(|arg| {
        // Variables of the documents are the shell's to fill in.
        let arg = arg.trim_matches(['"', '\'']);
        match arg.strip_prefix("~/") {
            Some(rest) => format!("\"$HOME/{rest}\""),
            None if arg.contains('$') => format!("\"{}\"", arg.replace(['"', '`', '\\'], "")),
            None => quoted(arg),
        }
    });
    let line: Vec<String> = [by.to_owned(), quoted(&file)]
        .into_iter()
        .chain(args)
        .collect();
    let why = match (does.is_empty(), is_told) {
        (false, _) => format!("It {}.", does.join(", ")),
        (true, true) => "Its documents say so.".to_owned(),
        (true, false) => "Files or programs are missing that it may bring.".to_owned(),
    };
    Some(Ok(Step {
        title: format!("Run its script {}", script.file.shown()),
        why,
        work: Work::Run {
            script: line.join(" "),
            folder,
            time: 900,
            provides: Vec::new(),
        },
    }))
}

fn told_step(entry: &Entry<'_>, row: &Told) -> Step {
    let title = match row.how {
        How::Package => format!("Install {}", row.names.first().map_or("it", String::as_str)),
        How::Script => "Run a script from the network".to_owned(),
        _ => "Download what it needs".to_owned(),
    };
    Step {
        title,
        why: format!("Told by {}.", name_of(&row.file)),
        work: Work::Run {
            script: told::shell(row),
            folder: entry.place(&row.folder),
            time: 900,
            // The repository's own package is newer than any that is here.
            provides: match ITSELF.is_in(&row.line) || NO_PROGRAM.is_in(&row.line) {
                true => Vec::new(),
                false => row.names.clone(),
            },
        },
    }
}

fn build_step(entry: &Entry<'_>, build: &Build) -> Step {
    let (name, package) = (quoted(&build.name), quoted(&build.package));
    let (script, time) = match build.tool {
        Tool::Cargo => (
            format!("cargo install --path . --bin {name} --root \"$HOME/.local\""),
            1500,
        ),
        Tool::Go => (
            format!("go build -trimpath -o \"$HOME/.local/bin/\"{name} {package}"),
            600,
        ),
    };
    Step {
        title: format!("Build {}", build.name),
        why: format!(
            "Its code starts {}, which its repository builds.",
            build.name
        ),
        work: Work::Run {
            script,
            folder: entry.place(&build.folder),
            time,
            provides: vec![build.name.clone()],
        },
    }
}

/// All steps of an entry and what else its owner should know.
pub fn setup(entry: &Entry<'_>) -> Setup {
    let own: Vec<_> = entry.own.values().cloned().collect();
    let guests: Vec<_> = entry.guests.values().cloned().collect();
    let lines = by_hand::lines(entry, &own);
    let mut puts = by_hand::copies(entry, &lines, &own);
    let found = settings::find(entry, &own, &mut puts);
    let mut out = Setup {
        yours: people::yours(entry, &lines, &own),
        ..Setup::default()
    };
    for (name, folder) in &entry.plan.mods {
        if !folder.lacks.is_empty() {
            out.lacks.insert(name.clone(), folder.lacks.clone());
        }
    }
    let builds = all_builds(entry, &own);
    let need = Need {
        is_open: !out.lacks.is_empty() || !builds.is_empty(),
        is_set: entry.files.iter().filter(|file| is_recipe(file)).count() > 1,
    };
    let (first, later) = installers(entry, &lines, &need, &mut out.left_out);
    let told = all_told(entry, &own, &guests, &mut out.left_out);
    let (itself, told): (Vec<Told>, Vec<Told>) = told
        .into_iter()
        .partition(|row| row.how == How::Package && ITSELF.is_in(&row.line));

    let mut steps = first;
    // The repository's own package: other scripts of it may start its programs.
    steps.extend(itself.iter().map(|row| told_step(entry, row)));
    steps.extend(later);
    steps.extend(own_build(entry, &out));
    steps.extend(packages(entry));
    // What builds this repository's own program makes the next steps needless.
    let is_own = |row: &&Told| {
        row.how == How::Package && row.line.to_lowercase().contains(&entry.repository)
    };
    let (own_told, other_told): (Vec<&Told>, Vec<&Told>) = told.iter().partition(is_own);
    let programs = own_told.iter().filter(|row| !NO_PROGRAM.is_in(&row.line));
    let brought: BTreeSet<&String> = programs.flat_map(|row| &row.names).collect();
    steps.extend(own_told.iter().map(|row| told_step(entry, row)));
    let builds = builds.iter().filter(|build| !brought.contains(&build.name));
    steps.extend(builds.map(|build| build_step(entry, build)));
    steps.extend(other_told.iter().map(|row| told_step(entry, row)));
    steps.extend(environments(entry, &lines));
    steps.extend(requirements(entry));
    steps.extend(puts.into_iter().map(|put| Step {
        title: format!("Put {} at {}", put.from.shown(), put.to.shown()),
        why: format!("Its documents say: {}", head(&put.line, 200)),
        work: Work::Copy {
            from: put.from,
            to: put.to,
        },
    }));
    for one in found {
        let (agent, kind) = (one.setting.agent.name(), one.setting.kind);
        let what = match kind {
            settings::Kind::StatusLine => "a status line",
            settings::Kind::Hooks => "hooks",
        };
        match one.skip {
            Some(why) => out.left_out.push(format!("{what} for {agent}: {why}")),
            None => steps.push(Step {
                title: format!("Add {what} to the settings of {agent}"),
                why: format!("Told by {}.", one.file),
                work: Work::Setting(one.setting),
            }),
        }
    }
    let mut seen: Vec<Work> = Vec::new();
    steps.retain(|step| {
        let is_new = !seen.contains(&step.work);
        seen.push(step.work.clone());
        is_new
    });
    if steps.len() > MOST_STEPS {
        let more = steps.split_off(MOST_STEPS);
        let more = more
            .into_iter()
            .map(|step| format!("{}: too many steps", step.title));
        out.left_out.extend(more);
    }
    out.steps = steps;
    out
}

fn is_recipe(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or_default();
    name.eq_ignore_ascii_case("recipe.md")
}

/// The scripts the documents name come first, before the repository's own package.
fn installers(
    entry: &Entry<'_>,
    lines: &[by_hand::Line],
    need: &Need,
    left_out: &mut Vec<String>,
) -> (Vec<Step>, Vec<Step>) {
    let mut scripts = by_hand::scripts(entry, lines);
    for file in programs::installers(entry) {
        if !scripts.iter().any(|script| script.file == file) {
            scripts.push(Script {
                file,
                args: Vec::new(),
                by: String::new(),
                is_told: false,
                is_from_home: false,
                is_own: false,
            });
        }
    }
    scripts.truncate(8);
    let mut found: Vec<(bool, usize, Step)> = Vec::new();
    for script in &scripts {
        match installer(entry, script, need) {
            Some(Ok(step)) => {
                let depth = script.file.shown().matches('/').count();
                found.push((!script.is_told, depth, step));
            }
            Some(Err(why)) => left_out.push(why),
            None => {}
        }
    }
    found.sort_by_key(|(is_untold, depth, _)| (*is_untold, *depth));
    found.truncate(MOST_INSTALLERS);
    let (told, others): (Vec<_>, Vec<_>) = found.into_iter().partition(|(untold, ..)| !untold);
    let steps = |all: Vec<(bool, usize, Step)>| all.into_iter().map(|(.., step)| step).collect();
    (steps(told), steps(others))
}

/// The commands of the documents that are steps, those of borrowed mods too if their
/// code starts what they install.
fn all_told(
    entry: &Entry<'_>,
    own: &[std::path::PathBuf],
    guests: &[std::path::PathBuf],
    left_out: &mut Vec<String>,
) -> Vec<Told> {
    let mut all = told::told(entry, own);
    for folder in guests {
        let Some((_, of)) = entry.plan.mods.iter().find(|(_, of)| of.folder == *folder) else {
            continue;
        };
        let theirs = Entry {
            root: &of.root,
            path: below(folder, &of.root),
            base: folder.clone(),
            repository: of.repository.clone().unwrap_or_default(),
            plan: entry.plan,
            own: std::iter::once((String::new(), folder.clone())).collect(),
            guests: std::collections::BTreeMap::new(),
            files: BTreeSet::new(),
        };
        let folder = std::slice::from_ref(folder);
        let starts = told::Starts::of(folder);
        let rows = told::told(&theirs, folder).into_iter();
        all.extend(rows.filter(|row| {
            row.skip.is_none()
                && [How::Package, How::Script].contains(&row.how)
                && row.names.iter().any(|name| starts.has(name))
        }));
    }
    all.retain(|row| {
        if let Some(why) = row.skip {
            if row.how != How::System {
                left_out.push(format!("{}: {why}", head(&row.line, 200)));
            }
            return false;
        }
        true
    });
    all
}

/// Programs that the code starts and the repositories can build.
fn all_builds(entry: &Entry<'_>, own: &[std::path::PathBuf]) -> Vec<Build> {
    let all: Vec<_> = own.iter().chain(entry.guests.values()).cloned().collect();
    let code = programs::texts(&all, &SOURCES);
    let documents = told::documents(entry.root, &entry.base, own).into_iter();
    let words: Vec<String> = documents.map(|(file, _)| super::read_doc(&file)).collect();
    let mut out = programs::builds(entry.root, &code, &words.join("\n"), own);
    for (name, folder) in &entry.guests {
        let Some(of) = entry.plan.mods.get(name) else {
            continue;
        };
        let folder = std::slice::from_ref(folder);
        let code = programs::texts(folder, &SOURCES);
        for build in programs::builds(&of.root, &code, "", folder) {
            if !out.iter().any(|other| other.name == build.name) {
                out.push(build);
            }
        }
    }
    out
}

/// The build script of the repository, where files are missing that it may make.
fn own_build(entry: &Entry<'_>, setup: &Setup) -> Option<Step> {
    if setup.lacks.is_empty() {
        return None;
    }
    let files = [
        entry.base.join("package.json"),
        entry.root.join("package.json"),
    ];
    let file = files.into_iter().find(|file| file.is_file())?;
    let about = crate::place::json::load_dict(&file)?;
    let scripts = about.get("scripts")?.as_object()?;
    let names = ["sync", "build", "generate", "bundle", "prepare", "vendor"];
    let name = names.into_iter().find(|name| scripts.contains_key(*name))?;
    let lacks: Vec<&str> = setup
        .lacks
        .values()
        .flatten()
        .take(4)
        .map(String::as_str)
        .collect();
    Some(Step {
        title: format!("Build it with npm run {name}"),
        why: format!("These files are missing: {}.", lacks.join(", ")),
        work: Work::Run {
            script: format!(
                "[ -d node_modules ] || npm install --no-audit --no-fund --loglevel=error\nnpm run {name}"
            ),
            folder: entry.place(file.parent().unwrap_or(entry.root)),
            time: 300,
            provides: Vec::new(),
        },
    })
}

fn packages(entry: &Entry<'_>) -> Vec<Step> {
    let quiet = "--omit=dev --no-audit --no-fund --loglevel=error";
    let all = programs::packages(entry).into_iter().map(|one| {
        let names = one.names.iter().take(6).map(String::as_str);
        let names: Vec<&str> = names.collect();
        let script = match &one.exact {
            Some(exact) => {
                let exact: Vec<String> = exact.iter().map(|name| quoted(name)).collect();
                let exact = exact.join(" ");
                format!("npm install --no-save --no-package-lock {quiet} {exact}")
            }
            None => format!("npm install {quiet}"),
        };
        Step {
            title: format!("Install the packages of {}", one.place.shown()),
            why: format!("It needs {}.", names.join(", ")),
            work: Work::Run {
                script,
                folder: one.place,
                time: 300,
                provides: Vec::new(),
            },
        }
    });
    all.collect()
}

fn requirements(entry: &Entry<'_>) -> Vec<Step> {
    let all = programs::requirements(entry).into_iter().map(|file| {
        let (folder, name) = match &file {
            Place::Repository(path) => {
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                (Place::Repository(folder.to_owned()), name.to_owned())
            }
            Place::Mod(of, path) => {
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                (Place::Mod(of.clone(), folder.to_owned()), name.to_owned())
            }
            other => (other.clone(), String::new()),
        };
        Step {
            title: format!("Install the Python packages of {}", file.shown()),
            why: "Its Python programs import them.".to_owned(),
            work: Work::Run {
                script: format!(
                    "python3 -m pip install --quiet --prefer-binary --target \"$HOME/python\" -r {}",
                    quoted(&name)
                ),
                folder,
                time: 300,
            provides: Vec::new(),
            },
        }
    });
    all.collect()
}

fn environments(entry: &Entry<'_>, lines: &[by_hand::Line]) -> Vec<Step> {
    let all = by_hand::environments(entry, lines).into_iter().map(|one| {
        let folder = one.folder.as_deref().unwrap_or(&entry.base);
        Step {
            title: format!("Make the Python environment {}", one.name),
            why: "Told by its documents.".to_owned(),
            work: Work::Run {
                script: format!("set -e\n{}", one.lines.join("\n")),
                folder: entry.place(folder),
                time: 600,
                provides: Vec::new(),
            },
        }
    });
    all.collect()
}
