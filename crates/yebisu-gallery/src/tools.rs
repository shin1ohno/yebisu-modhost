//! Programs that an entry's own documents tell its owner to install, with the
//! command as it stands there. Nothing here runs a command; the person sees it
//! and decides.

use std::{
    collections::BTreeSet,
    env,
    ffi::{OsStr, OsString},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::place::{
    files::names,
    json,
    text::{self, patterns, strip},
};

patterns! {
    FENCE = r"(?sm)^( *)(`{3,}|~{3,})([^\n]*)\n(.*?)^\1\2";
    INLINE = r"`([^`\n]{6,300})`";
    PROMPT = r"^\s*(?:[$%>]|PS>)\s+";
    COMMENT = r"\s+#(?!\{).*$";
    SUDO = r"^sudo\s+(?:-\w+\s+)*";
    JOINED = r"\\\n\s*";
    AND_THEN = r"\s*(?:&&|;)\s*";
    PACKAGE = r"^(?:cargo (?:b?install|binstall)|go install|(?:npm|pnpm|bun) (?:i|install|add)\b(?=.* (?:-g|--global)\b)|yarn global add|(?:python3? -m )?pip3? install|pipx install|uv tool install|uv pip install|gem install|deno install|npx (?:(?:-y|--yes) )?skills? add|gh extension install)\b";
    SYSTEM = r"^(?:brew (?:re)?install|apt(?:-get)? install|dnf install|pacman -S|port install)\b";
    SCRIPT = r"^curl\b[^|]*https?://[^|]*\|\s*(?:sudo )?(?:\w+=\S+ )*(?:ba|z|da)?(?:sh|python3?|node)\b";
    HOLE = r"<[^>\s][^>]*>|…|\.\.\.|\bv?X\.Y(\.Z)?\b|\bYOUR|\byour-|\bOWNER\b|/path/to|\{\w+\}";
    UNDO = r"uninstall|--remove\b|--update\b|--upgrade\b|\bupgrade\b|--help\b|--version\b|--dry-run";
    /// Herdr and the agents are the person's own business.
    OTHERS = r"releases\.herdr\.dev|github\.com/herdrdev/|claude\.ai/install|chatgpt\.com/codex|\bherdr(?:-core|-app)?(?:@|$)|@openai/codex|@anthropic-ai/claude-code|\bopencode-ai\b|@google/gemini-cli|pi-coding-agent";
    REQUIREMENTS = r"^(?:python3? -m )?pip3? install|^uv pip install";
    LOCAL = r"\s(-r|-e|--editable|-p|--python)\b";
    IN_JSON = r"(?:^|[`:(\s])((?:cargo b?install|go install|npm (?:i|install) |pnpm add|bun add|pipx? install|uv tool install|npx (?:-y )?skills add|brew install|curl )[^`\n;)&,]*)";
    QUERY = r"[?#].*$";
    VERSION = r"(?<=.)(@|==|>=|~=)[^/]*$";
    EXTRAS = r"\[.*\]$";
}

const MOST_BYTES: usize = 400_000;
const MOST_TOOLS: usize = 40;

/// Options of package programs that take a value.
const VALUED: [&str; 25] = [
    "--git",
    "--tag",
    "--branch",
    "--rev",
    "--root",
    "--path",
    "--features",
    "--bin",
    "--version",
    "-F",
    "--python",
    "-p",
    "--with",
    "--from",
    "--registry",
    "-n",
    "--name",
    "--index-url",
    "-i",
    "-r",
    "--allow",
    "-t",
    "-j",
    "--locked-version",
    "--target",
];

/// Words of package programs that name nothing.
const VERBS: [&str; 34] = [
    "add",
    "apt",
    "apt-get",
    "binstall",
    "bun",
    "brew",
    "cargo",
    "deno",
    "dnf",
    "extension",
    "gem",
    "gh",
    "global",
    "go",
    "i",
    "install",
    "npm",
    "npx",
    "pacman",
    "pip",
    "pip3",
    "pipx",
    "pnpm",
    "port",
    "python",
    "python3",
    "reinstall",
    "skill",
    "skills",
    "sudo",
    "tool",
    "uv",
    "winget",
    "yarn",
];

/// Install scripts that are known by their address.
const SCRIPTS: [(&str, &str); 6] = [
    ("bun.sh/install", "bun"),
    ("sh.rustup.rs", "cargo"),
    ("astral.sh/uv", "uv"),
    ("deno.land/install", "deno"),
    ("nodesource", "node"),
    ("nvm-sh/nvm", "node"),
];

/// A program the documents ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    pub command: String,
    /// None of the names it may have is on this host's PATH.
    pub is_missing: bool,
}

/// The programs a person can start on this host.
#[derive(Clone, Debug, Default)]
pub struct Programs(Vec<PathBuf>);

impl Programs {
    pub fn new(path: &OsStr) -> Self {
        Self(env::split_paths(path).collect())
    }

    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// The one that a shell would start.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let is_program = |path: &PathBuf| {
            path.metadata()
                .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
        };
        let mut all = self.0.iter().map(|folder| folder.join(name));
        all.find(is_program).filter(|_| !name.contains('/'))
    }

    pub fn path(&self) -> OsString {
        env::join_paths(&self.0).unwrap_or_default()
    }
}

/// The entry's own documents; where its folder has none, those of the nearest
/// folder above it.
fn documents(root: &Path, base: &Path, mods: &[&Path]) -> Vec<PathBuf> {
    let read_me = |folder: &Path| -> Vec<PathBuf> {
        names(folder)
            .into_iter()
            .filter(|name| ["recipe.md", "readme.md"].contains(&name.to_lowercase().as_str()))
            .map(|name| folder.join(name))
            .collect()
    };
    let mut found = Vec::new();
    for folder in base.ancestors() {
        found = read_me(folder);
        if !found.is_empty() || folder == root || !folder.starts_with(root) {
            break;
        }
    }
    for folder in mods {
        found.extend(read_me(folder));
        found.push(folder.join("mod.json"));
    }
    let mut seen = BTreeSet::new();
    found.retain(|path| seen.insert(path.clone()));
    found
}

pub(crate) fn clean(line: &str) -> String {
    let line = PROMPT.replace(line, |_| String::new());
    let line = COMMENT.replace(strip(&line), |_| String::new());
    SUDO.replace(&line, |_| String::new())
}

pub(crate) fn split(line: &str) -> Vec<String> {
    let parts = AND_THEN.split(line).into_iter().map(clean);
    parts.filter(|part| !part.is_empty()).collect()
}

/// What a package command installs: the names a program of it may have, the
/// likeliest first.
pub(crate) fn package_names(command: &str) -> Vec<String> {
    let mut found: Vec<&str> = Vec::new();
    let mut words = command.split_whitespace().enumerate();
    while let Some((at, word)) = words.next() {
        match word {
            "--bin" | "--name" | "-n" => found
                .splice(0..0, words.next().map(|(_, name)| name))
                .for_each(drop),
            "--git" | "--path" => found.extend(words.next().map(|(_, name)| name)),
            option if VALUED.contains(&option) => drop(words.next()),
            name if at > 0 && !name.starts_with('-') && !name.contains('=') => found.push(name),
            _ => {}
        }
    }
    let mut names: Vec<String> = Vec::new();
    for name in found {
        if VERBS.contains(&name) && name != "bun" {
            continue;
        }
        let name = QUERY.replace(name.trim_matches(['\'', '"']), |_| String::new());
        let name = VERSION.replace(&name, |_| String::new());
        let name = EXTRAS.replace(&name, |_| String::new());
        let name = name.trim_end_matches('/');
        let name = name.strip_suffix(".git").unwrap_or(name);
        let name = name.rsplit('/').next().unwrap_or_default().to_owned();
        if !["", ".", ".."].contains(&name.as_str()) && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

pub(crate) fn strings<'v>(value: &'v Value, out: &mut Vec<&'v str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(values) => values.iter().for_each(|value| strings(value, out)),
        Value::Object(dict) => dict.values().for_each(|value| strings(value, out)),
        _ => {}
    }
}

/// Whether a piece of code in this language can be for a shell.
pub(crate) fn is_shell(language: &str) -> bool {
    let shells = [
        "",
        "sh",
        "bash",
        "shell",
        "zsh",
        "console",
        "shell-session",
        "shellsession",
        "terminal",
        "text",
    ];
    let language = strip(language).to_lowercase();
    shells.contains(&language.split(' ').next().unwrap_or_default())
}

/// The commands of one document.
fn commands(path: &Path) -> Vec<String> {
    if path.extension().is_some_and(|end| end == "json") {
        let value = json::load(path).unwrap_or_default();
        let mut said = Vec::new();
        strings(&value, &mut said);
        return said
            .into_iter()
            .flat_map(|text| IN_JSON.all(text))
            .map(|found| clean(found.text(1).trim_end_matches(['.', ' '])))
            .collect();
    }
    let text = text::read_doc(path).unwrap_or_default();
    let text = text::head(&text, MOST_BYTES);
    let mut out = Vec::new();
    for block in FENCE.all(text) {
        if !is_shell(block.text(3)) {
            continue;
        }
        let code = JOINED.replace(block.text(4), |_| " ".to_owned());
        let lines = code.split('\n').map(clean);
        let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
        out.extend(lines.flat_map(|line| split(&line)));
    }
    let running = FENCE.replace(text, |_| String::new());
    for code in INLINE.all(&running) {
        out.extend(split(code.text(1)));
    }
    out
}

/// The programs an entry's documents ask for, in the order they stand there.
pub fn wanted(root: &Path, base: &Path, mods: &[&Path], here: &Programs) -> Vec<Tool> {
    let mut out: Vec<Tool> = Vec::new();
    let mut seen = BTreeSet::new();
    for path in documents(root, base, mods) {
        for command in commands(&path) {
            let is_plain = !HOLE.is_in(&command) && !UNDO.is_in(&command);
            if !is_plain || OTHERS.is_in(&command) || !seen.insert(command.clone()) {
                continue;
            }
            let names = if SCRIPT.is_in(&command) {
                let known = SCRIPTS.iter().find(|(part, _)| command.contains(part));
                known
                    .map(|(_, name)| (*name).to_owned())
                    .into_iter()
                    .collect()
            } else if PACKAGE.is_in(&command) || SYSTEM.is_in(&command) {
                let names = package_names(&command);
                // The entry's own requirements, not a program.
                if REQUIREMENTS.is_in(&command) && LOCAL.is_in(&command) || names.is_empty() {
                    continue;
                }
                names
            } else {
                continue;
            };
            let is_here = names.iter().any(|name| here.has(name));
            // The same program by way of another package manager.
            let is_known = names.first().is_some_and(|name| {
                out.iter()
                    .any(|tool| tool.name == *name && tool.is_missing == !is_here)
            });
            if is_known {
                continue;
            }
            out.push(Tool {
                name: names.into_iter().next().unwrap_or_default(),
                command: crate::shorten(&command, 500),
                is_missing: !is_here,
            });
            if out.len() >= MOST_TOOLS {
                return out;
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
