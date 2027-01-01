//! What an entry's own documents tell its owner to install: commands in RECIPE.md,
//! README.md and mod.json.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Entry, read_doc};
use crate::{
    place::{
        files::{below, names, walk},
        json,
        text::{Pattern, literal, patterns, strip},
    },
    tools::{clean, is_shell, package_names, split, strings},
};

patterns! {
    PACKAGE = r"^(?:cargo (?:b?install|binstall)|go install|(?:npm|pnpm|bun) (?:i|install|add)\b(?=.* (?:-g|--global)\b)|yarn global add|(?:python3? -m )?pip3? install|pipx install|uv tool install|uv pip install|gem install|deno install|npx (?:(?:-y|--yes) )?skills? add|gh extension install)\b";
    SYSTEM = r"^(?:brew (?:re)?install|apt(?:-get)? install|dnf install|pacman -S|winget install|port install)\b";
    SCRIPT = r"^curl\b[^|]*https?://[^|]*\|\s*(?:sudo )?(?:\w+=\S+ )*(?:ba|z|da)?(?:sh|python3?|node)\b";
    RELEASE = r"^(?:\w+=.*)?(?:curl|wget)\b.*(?:https?://|\$)|^gh release download\b|^git clone\b";
    UNDO = r"uninstall|--remove\b|--update\b|--upgrade\b|\bupgrade\b|--help\b|--version\b|--dry-run";
    OTHERS = r"releases\.herdr\.dev|github\.com/herdrdev/|claude\.ai/install|chatgpt\.com/codex|\bherdr(?:-core|-app)?(?:@|$)|@openai/codex|@anthropic-ai/claude-code|\bopencode-ai\b|@google/gemini-cli|pi-coding-agent";
    FOR_MAC = r"(?i)darwin|macos|\.dmg\b";
    FOR_LINUX = r"(?i)linux|uname";
    REQUIREMENTS = r"^(?:python3? -m )?pip3? install|^uv pip install";
    LOCAL = r"\s(-r|-e|--editable|-p|--python)\b";
    ITSELF = r"--path|\s\.(\s|$)";
    FENCE = r"(?ms)^( *)(`{3,}|~{3,})([^\n]*)\n(.*?)^\1\2";
    JOINED = r"\\\n\s*";
    INLINE = r"`([^`\n]{6,300})`";
    DOWNLOADS = r"/releases/|release download";
    UNPACKS = r"\btar\b|\bunzip\b";
    INTO_MODS = r"herdr-app/mods";
    WIPES = r"\brm -rf\b";
    IN_JSON = r"(?:^|[`:(\s])((?:cargo b?install|go install|npm (?:i|install) |pnpm add|bun add|pipx? install|uv tool install|npx (?:-y )?skills add|brew install|curl )[^`\n;)&,]*)";
    NAMES_A_FILE = r"\s(?:--path|-r|--requirement)[ =]?([\w./-]+)|\s(?:-e|--editable)[ =]([\w./-]+)";
    NAMES_ITSELF = r"\s\.(?:/)?(?:\[[\w,-]+\])?(?:\s|$)";
    FOR_PYTHON = r"^(?:uv|pip|pipx|python)";
    FOR_CARGO = r"^cargo";
    FOR_GO = r"^go\b";
    FOR_NODE = r"^(?:npm|pnpm|yarn|bun)";
    HOLE = r"<[^>\s][^>]*>|…|\.\.\.|\bv?X\.Y(\.Z)?\b|\bYOUR|\byour-|\bOWNER\b|/path/to|\{\w+\}";
}

/// Whether there is something to fill in.
pub fn has_hole(text: &str) -> bool {
    HOLE.is_in(text)
}

/// Install scripts that are known by their address.
const INSTALLERS: [(&str, &str); 6] = [
    ("bun.sh/install", "bun"),
    ("sh.rustup.rs", "cargo"),
    ("astral.sh/uv", "uv"),
    ("deno.land/install", "deno"),
    ("nodesource", "node"),
    ("nvm-sh/nvm", "node"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// One package command.
    Package,
    /// `curl … | sh`
    Script,
    /// A whole piece of code that downloads a release or clones a repository.
    Block,
    /// A package manager of the system.
    System,
}

/// A command of a document.
#[derive(Clone, Debug)]
pub struct Told {
    pub file: PathBuf,
    pub line: String,
    pub how: How,
    /// The folder it has to run in.
    pub folder: PathBuf,
    /// Names a program of it may have, the likeliest first.
    pub names: Vec<String>,
    /// Why it is not run.
    pub skip: Option<&'static str>,
}

/// The documents of an entry, and whether they are those of a folder above it, of
/// which only what concerns the entry counts.
pub fn documents(root: &Path, base: &Path, mods: &[PathBuf]) -> Vec<(PathBuf, bool)> {
    let read_me = |folder: &Path| -> Vec<PathBuf> {
        let all = names(folder).into_iter();
        let all = all.filter(|name| ["recipe.md", "readme.md"].contains(&&*name.to_lowercase()));
        all.map(|name| folder.join(name)).collect()
    };
    let folders = || {
        base.ancestors()
            .take_while(|folder| folder.starts_with(root))
    };
    let mut found: Vec<PathBuf> = folders()
        .map(read_me)
        .find(|found| !found.is_empty())
        .unwrap_or_default();
    let about = base.join("mod.json");
    found.extend(about.is_file().then_some(about));
    for folder in mods {
        let all = ["README.md", "RECIPE.md", "mod.json"].map(|name| folder.join(name));
        found.extend(all.into_iter().filter(|path| path.is_file()));
    }
    let mut out: Vec<(PathBuf, bool)> = Vec::new();
    let own = found.into_iter().map(|path| (path, false));
    let above = folders().skip(1).flat_map(read_me).map(|path| (path, true));
    for (path, is_above) in own.chain(above) {
        if !out.iter().any(|(other, _)| *other == path) {
            out.push((path, is_above));
        }
    }
    out
}

/// The folder a command of a document has to run in: the document's own, or, where
/// that lacks what the command names, the nearest one of the repository that has it.
pub fn folder_for(line: &str, folder: &Path, root: &Path, base: &Path) -> PathBuf {
    let files = NAMES_A_FILE.all(line);
    let files: Vec<&str> = files
        .iter()
        .filter_map(|groups| groups.get(1).or_else(|| groups.get(2)))
        .filter(|name| ![".", "./"].contains(name))
        .collect();
    let manifests: [(&Pattern, &[&str]); 4] = [
        (&FOR_PYTHON, &["pyproject.toml", "setup.py", "setup.cfg"]),
        (&FOR_CARGO, &["Cargo.toml"]),
        (&FOR_GO, &["go.mod"]),
        (&FOR_NODE, &["package.json"]),
    ];
    let here: Vec<&str> = manifests
        .iter()
        .filter(|(of, _)| NAMES_ITSELF.is_in(line) && of.is_in(line))
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    let fits = |folder: &Path| {
        files.iter().all(|name| folder.join(name).exists())
            && (here.is_empty() || here.iter().any(|name| folder.join(name).is_file()))
    };
    let is_any = files.is_empty() && here.is_empty();
    if is_any || fits(folder) || !folder.starts_with(root) {
        return folder.to_owned();
    }
    let above = folder
        .ancestors()
        .take_while(|folder| folder.starts_with(root));
    let mut spots = vec![base.to_owned()];
    spots.extend(above.skip(1).map(Path::to_owned));
    let keep = |above: &Path, name: &str| {
        ![".git", "node_modules", "tests", "test"].contains(&name)
            && below(above, root).matches('/').count() < 3
    };
    spots.extend(walk(root, &keep).into_iter().map(|part| part.path));
    let found = spots.into_iter().find(|folder| fits(folder));
    found.unwrap_or_else(|| folder.to_owned())
}

struct Reader<'a> {
    entry: &'a Entry<'a>,
    rows: Vec<Told>,
}

impl Reader<'_> {
    fn row(&mut self, row: Told) {
        if self.rows.iter().any(|other| other.line == row.line) {
            return;
        }
        let line = &row.line;
        let skip = row.skip.or_else(|| {
            if HOLE.is_in(line) {
                Some("has a place to fill in")
            } else if UNDO.is_in(line) {
                Some("removes, updates or only shows")
            } else if OTHERS.is_in(line) {
                Some("is about Herdr or an agent, which is yours to install")
            } else {
                let (here, other, why) = if cfg!(target_os = "macos") {
                    (&FOR_MAC, &FOR_LINUX, "is for Linux")
                } else {
                    (&FOR_LINUX, &FOR_MAC, "is for macOS")
                };
                (other.is_in(line) && !here.is_in(line)).then_some(why)
            }
        });
        self.rows.push(Told { skip, ..row });
    }

    fn one(&mut self, file: &Path, command: &str) {
        let folder = file.parent().unwrap_or(self.entry.root);
        let row = |how, names, skip| Told {
            file: file.to_owned(),
            line: command.to_owned(),
            how,
            folder: folder_for(command, folder, self.entry.root, &self.entry.base),
            names,
            skip,
        };
        let row = if PACKAGE.is_in(command) {
            let names = package_names(command);
            // The entry's own requirements have a step of their own.
            if REQUIREMENTS.is_in(command) && (LOCAL.is_in(command) || names.is_empty()) {
                return;
            }
            let is_nothing = names.is_empty() && !ITSELF.is_in(command);
            row(How::Package, names, is_nothing.then_some("names nothing"))
        } else if SYSTEM.is_in(command) {
            let why = "needs the package manager of the computer";
            row(How::System, package_names(command), Some(why))
        } else if SCRIPT.is_in(command) {
            let known = INSTALLERS.iter().find(|(part, _)| command.contains(part));
            let names = known.map(|(_, name)| (*name).to_owned());
            row(How::Script, names.into_iter().collect(), None)
        } else {
            return;
        };
        self.row(row);
    }

    fn json(&mut self, file: &Path) {
        let value: Value = json::load(file).unwrap_or_default();
        let mut said = Vec::new();
        strings(&value, &mut said);
        for text in said {
            for found in IN_JSON.all(text) {
                self.one(file, &clean(found.text(1).trim_end_matches(['.', ' '])));
            }
        }
    }

    fn text(&mut self, file: &Path) {
        let text = read_doc(file);
        for fence in FENCE.all(&text) {
            if !is_shell(fence.text(3)) {
                continue;
            }
            let code = JOINED.replace(fence.text(4), |_| " ".to_owned());
            let lines = code.split('\n').map(clean);
            let lines: Vec<String> = lines
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .collect();
            let parts: Vec<String> = lines.iter().flat_map(|line| split(line)).collect();
            if !self.block(file, &lines, &parts) {
                for part in parts {
                    self.one(file, &part);
                }
            }
        }
        let running = FENCE.replace(&text, |_| String::new());
        for code in INLINE.all(&running) {
            for part in split(code.text(1)) {
                self.one(file, &part);
            }
        }
    }

    /// Whether the piece downloads something foreign, and so is one step.
    fn block(&mut self, file: &Path, lines: &[String], parts: &[String]) -> bool {
        let is_own = |part: &String| part.to_lowercase().contains(&self.entry.repository);
        let loads = parts
            .iter()
            .filter(|part| RELEASE.is_in(part) && !SCRIPT.is_in(part));
        let has_release = DOWNLOADS.is_in(&parts.join("\n"));
        let foreign: Vec<&String> = loads
            .filter(|part| {
                if part.starts_with("git clone") {
                    !is_own(part) && part.contains("://")
                } else {
                    has_release
                }
            })
            .collect();
        let whole = lines.join("\n");
        if foreign.is_empty() || WIPES.is_in(&whole) {
            return false;
        }
        let mut unpacks = lines.iter().filter(|line| UNPACKS.is_in(line)).peekable();
        let only_mods = unpacks.peek().is_some() && unpacks.all(|line| INTO_MODS.is_in(line));
        let is_placing = only_mods && foreign.iter().all(|part| is_own(part));
        let skip = is_placing.then_some("only puts the entry's own files in place");
        self.row(Told {
            file: file.to_owned(),
            line: whole,
            how: How::Block,
            folder: file.parent().unwrap_or(self.entry.root).to_owned(),
            names: Vec::new(),
            skip,
        });
        true
    }
}

/// All commands the documents give, those that are not run with the reason.
pub fn told(entry: &Entry<'_>, mods: &[PathBuf]) -> Vec<Told> {
    let mut reader = Reader {
        entry,
        rows: Vec::new(),
    };
    let documents = documents(entry.root, &entry.base, mods);
    let (above, own): (Vec<_>, Vec<_>) = documents.into_iter().partition(|(_, above)| *above);
    for (file, _) in own {
        if file.extension().is_some_and(|end| end == "json") {
            reader.json(&file);
        } else {
            reader.text(&file);
        }
    }
    let count = reader.rows.len();
    for (file, _) in above {
        reader.text(&file);
    }
    // Of the documents above the entry: what installs a program its code starts, or its
    // own repository's package or skill.
    let starts = Starts::of(mods);
    let above = reader.rows.split_off(count).into_iter().filter(|row| {
        let is_own = row.line.to_lowercase().contains(&entry.repository);
        row.how != How::Block
            && (row.names.iter().any(|name| starts.has(name))
                || is_own && (row.how != How::Script || mods.is_empty()))
    });
    reader.rows.extend(above.collect::<Vec<_>>());
    reader.rows
}

/// The code of some mods, to tell whether it starts a program.
pub struct Starts(String);

impl Starts {
    pub fn of(mods: &[PathBuf]) -> Self {
        let ends = [".js", ".mjs", ".sh", ".py", ".json"];
        Self(super::programs::texts(mods, &ends))
    }

    pub fn has(&self, name: &str) -> bool {
        let named = Pattern::new(format!(r#"["'`/]{}(?:["'`]| )"#, literal(name)));
        name.len() > 1 && named.is_in(&self.0)
    }
}

/// The line as its owner would run it, with the user's folders where the document
/// names the system's. `HOME` is the entry's own.
pub fn shell(row: &Told) -> String {
    let sudo = Pattern::new(r"(^|[\s|&;(])sudo\s+(?:-\w+\s+)*");
    let line = sudo.replace(&row.line, |groups| groups.text(1).to_owned());
    let line = line.replace("/usr/local/bin", "$HOME/.local/bin");
    match row.how {
        How::Block => return format!("set -e\n{line}"),
        How::Script => return format!("set -o pipefail\n{line}"),
        _ => {}
    }
    let pip = "python3 -m pip install --quiet --prefer-binary --target \"$HOME/python\"";
    for (from, to) in [
        (
            r"^(?:pnpm|yarn global) (?:add|i|install)?\b",
            "npm install --global",
        ),
        (r"^(?:(?:python3? -m )?pip3?|uv pip) install\b", pip),
    ] {
        let from = Pattern::new(from);
        if from.is_in(&line) {
            return from.replace(&line, |_| to.to_owned());
        }
    }
    if line.starts_with("gem install") {
        return format!(
            "{line} --no-document --bindir \"$HOME/.local/bin\" --install-dir \"$HOME/gems\""
        );
    }
    let builds = Pattern::new(r"^npm (?:i|install|add)\b.*\s\.(?:\s|$)");
    if builds.is_in(&line) {
        return format!(
            "[ -d node_modules ] || npm install --no-audit --no-fund\nnpm run build --if-present\n{line}"
        );
    }
    let skills = Pattern::new(r"^npx .*skills? add");
    let is_sure = Pattern::new(r"\s-y\b|--yes");
    if skills.is_in(&line) && !is_sure.is_in(&line) {
        return format!("{line} --yes --global");
    }
    line
}

/// For the person: the document without the way to it.
pub fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    strip(&name.to_string_lossy()).to_owned()
}
