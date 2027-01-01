//! What the code of an entry would do, as far as reading it tells. Names that a
//! script makes at run time escape it; the texts for the person say so.

use std::{collections::BTreeSet, ffi::OsStr, fs, os::unix::fs::PermissionsExt, path::Path};

use crate::place::{
    Plan, Source,
    text::{self, Groups, fault_count, patterns},
};

patterns! {
    CALL = r#"(?<![\w.])(?:exec|execFile|spawn)\(\s*(?:(["'])([^"'\n]{1,200})\1|`([^`\n]{1,200})`|([^"'`\s)]))"#;
    /// In an options object: `{ command: ["git", ...] }`, `run: "git"`.
    COMMAND = r#"\b(?:command|program|run)["']?\s*:\s*\[\s*["']([^"'\n]{1,200})["']"#;
    CORE = r"(?<![\w.])hc\(";
    SHELL_TEXT = r#"["'](?:-l?c|-ce|-lic)["']\s*,\s*(?:"((?:[^"\\\n]|\\.)+)"|'((?:[^'\\\n]|\\.)+)'|`((?:[^`\\]|\\.)+)`)"#;
    /// The word after the start of a command, and after words that take one.
    SHELL_WORD = r"(?:^|[|;&(\n{!])\s*(?:(?:if|then|elif|else|while|until|do|time|exec|command|nohup|sudo|env)\s+)*(?:\w+=\S*\s+)*([A-Za-z][\w.+-]{1,40})(?=\s|$|[;|&)])";
    HOST = r#"(?:https?|wss?)://(?:[^\s/"'`$@]{1,200}@)?([A-Za-z0-9][A-Za-z0-9.-]{1,200})"#;
    WRITES = r"(?<![\w.])(?:writeTextFile|writeFile|appendFile|mkdir|rm|rmdir|unlink|rename|copyFile|symlink|cp)\(|\bfs\w*\.(?:writeFile|appendFile|mkdir|rm|rmdir|unlink|rename|copyFile|symlink|cp)\(";
    NETWORK = r#"(?<![\w.])(?:fetch|connect)\(|\bnew WebSocket\(|from\s*["'](?:node:)?(?:net|http|https|dgram)["']"#;
    HOME_READ = r"(?<![\w.])(?:readTextFile|readFile|readdir|watchFolder)\(|\bfs\w*\.(?:readFile|readdir|stat|open)\(";
}

/// Words of a shell that are no programs.
const SHELL_WORDS: [&str; 46] = [
    "break", "case", "cd", "command", "continue", "declare", "do", "done", "echo", "elif", "else",
    "esac", "eval", "exec", "exit", "export", "false", "fi", "for", "function", "getopts", "hash",
    "if", "in", "local", "printf", "pwd", "read", "readonly", "return", "set", "shift", "source",
    "test", "then", "time", "trap", "true", "type", "typeset", "ulimit", "umask", "unset", "until",
    "wait", "while",
];

/// Programs that change files.
const CHANGERS: [&str; 14] = [
    "chmod", "cp", "dd", "install", "ln", "mkdir", "mktemp", "mv", "rm", "rmdir", "rsync", "tar",
    "tee", "touch",
];

/// Addresses that stand for no connection.
const NO_HOSTS: [&str; 6] = [
    "www.w3.org",
    "example.com",
    "example.org",
    "schemas.microsoft.com",
    "json-schema.org",
    "www.example.com",
];

/// What was found in the scripts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    pub programs: BTreeSet<String>,
    /// It also starts programs whose names are made at run time.
    pub starts_others: bool,
    /// It runs text as a shell script.
    pub runs_shell: bool,
    pub hosts: BTreeSet<String>,
    pub uses_network: bool,
    pub writes_files: bool,
    pub reads_files: bool,
    /// The scripts are too large to be read whole, so it may do more than this.
    pub is_incomplete: bool,
    /// Programs and scripts in other languages that come with it, by their
    /// path. They were not looked into.
    pub brought: BTreeSet<String>,
}

/// The first quoted or bare text a pattern caught.
fn caught<'t>(groups: &Groups<'t>, from: usize, to: usize) -> Option<&'t str> {
    (from..=to).find_map(|group| groups.get(group))
}

/// The program's own name: `/bin/sh` is `sh`.
fn name_of(command: &str) -> Option<String> {
    let first = command.split_whitespace().next()?;
    let name = first.rsplit('/').next()?;
    let is_name = !name.is_empty()
        && name.len() <= 60
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c));
    is_name.then(|| name.to_owned())
}

pub fn scan(script: &str) -> Findings {
    let faults = fault_count();
    let mut found = Findings {
        uses_network: NETWORK.is_in(script),
        writes_files: WRITES.is_in(script),
        reads_files: HOME_READ.is_in(script),
        ..Findings::default()
    };
    for call in CALL.all(script) {
        let command = call.get(2).or_else(|| call.get(3));
        match command.and_then(name_of) {
            Some(name) => {
                found.programs.insert(name);
            }
            None => found.starts_others = true,
        }
    }
    for call in COMMAND.all(script) {
        let name = name_of(call.text(1));
        // `mod.command` is one of Herdr's own.
        found
            .programs
            .extend(name.filter(|name| !name.contains('.')));
    }
    if CORE.is_in(script) {
        found.programs.insert("hc".to_owned());
    }
    for text in SHELL_TEXT.all(script) {
        found.runs_shell = true;
        let text = caught(&text, 1, 3).unwrap_or_default().replace("\\n", "\n");
        for word in SHELL_WORD.all(&text) {
            let word = word.text(1);
            if !SHELL_WORDS.contains(&word) && is_program(word) {
                found.programs.insert(word.to_owned());
            }
        }
    }
    if found
        .programs
        .iter()
        .any(|name| CHANGERS.contains(&name.as_str()))
    {
        found.writes_files = true;
    }
    for host in HOST.all(script) {
        let host = host.text(1).trim_end_matches('.').to_lowercase();
        let is_host = host == "localhost" || host.contains('.');
        if is_host && !NO_HOSTS.contains(&host.as_str()) {
            found.hosts.insert(host);
        }
    }
    found.is_incomplete = fault_count() != faults;
    found
}

/// Words at the start of a line of a script are often its functions; only what
/// looks like a program's name counts.
fn is_program(word: &str) -> bool {
    word.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.+".contains(c))
        && !word.ends_with('.')
}

/// All scripts of a plan.
pub fn code_of(plan: &Plan) -> String {
    scripts_of(plan, &mut BTreeSet::new())
}

/// What all scripts of a plan do: of exactly the files that an installation
/// copies, links between them included.
pub fn scan_plan(plan: &Plan) -> Findings {
    let mut brought = BTreeSet::new();
    let scripts = scripts_of(plan, &mut brought);
    Findings {
        brought,
        ..scan(&scripts)
    }
}

fn scripts_of(plan: &Plan, brought: &mut BTreeSet<String>) -> String {
    let mut scripts = Vec::new();
    let mut look = |name: &str, path: &Path| {
        let end = path.extension().and_then(OsStr::to_str);
        let end = end.unwrap_or_default().to_lowercase();
        if ["js", "mjs", "cjs"].contains(&end.as_str()) {
            scripts.extend(text::read(path));
        } else if is_program_file(&end, path) {
            brought.insert(name.to_owned());
        }
    };
    for (name, folder) in &plan.mods {
        for file in folder.files.files() {
            look(&format!("{name}/{}", file.below.display()), &file.path);
        }
        for (below, source) in &folder.extra {
            if let Source::File(path) = source {
                look(&format!("{name}/{below}"), path);
            }
        }
    }
    for (name, path) in &plan.beside {
        look(name, path);
    }
    let changed = plan.mods.values().flat_map(|folder| folder.changed());
    scripts.extend(changed.map(|(_, text)| text.to_owned()));
    scripts.join("\n")
}

/// Something that another program can run, by its name or its rights.
fn is_program_file(end: &str, file: &Path) -> bool {
    let ends = [
        "bash", "exe", "fish", "jar", "lua", "php", "pl", "ps1", "py", "rb", "sh", "ts", "wasm",
        "zsh",
    ];
    let is_plain = [
        "css", "gif", "jpg", "json", "md", "mp3", "png", "svg", "ttf", "txt", "wav",
    ];
    ends.contains(&end)
        || !is_plain.contains(&end)
            && fs::metadata(file).is_ok_and(|about| about.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
