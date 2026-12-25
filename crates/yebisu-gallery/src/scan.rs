//! What the code of an entry would do, as far as reading it tells. Names that a
//! script makes at run time escape it; the texts for the person say so.

use std::collections::BTreeSet;

use crate::place::{
    Plan,
    files::sources,
    text::{Groups, patterns},
};

patterns! {
    CALL = r#"(?<![\w.])(?:exec|execFile|spawn)\(\s*(?:(["'])([^"'\n]{1,200})\1|`([^`\n]{1,200})`|([^"'`\s)]))"#;
    /// In an options object: `{ command: ["git", ...] }`, `run: "git"`.
    COMMAND = r#"\b(?:command|program|run)["']?\s*:\s*\[\s*["']([^"'\n]{1,200})["']"#;
    CORE = r"(?<![\w.])hc\(";
    SHELL_TEXT = r#"["'](?:-l?c|-ce|-lic)["']\s*,\s*(?:"((?:[^"\\\n]|\\.){1,4000})"|'((?:[^'\\\n]|\\.){1,4000})'|`((?:[^`\\]|\\.){1,8000})`)"#;
    SHELL_WORD = r"(?:^|[|;&(\n]|\$\(|&&|\|\||\bthen\b|\bdo\b|\belse\b)\s*(?:\w+=\S*\s+)*([A-Za-z][\w.+-]{1,40})(?=\s|$|[;|&)])";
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
        found.programs.extend(name_of(call.text(1)));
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
    found
}

/// Words at the start of a line of a script are often its functions; only what
/// looks like a program's name counts.
fn is_program(word: &str) -> bool {
    word.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.+".contains(c))
        && !word.ends_with('.')
}

/// What all scripts of a plan do.
pub fn scan_plan(plan: &Plan) -> Findings {
    let scripts: Vec<String> = plan
        .mods
        .values()
        .map(|folder| sources(&folder.folder))
        .collect();
    scan(&scripts.join("\n"))
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
