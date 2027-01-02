//! Status lines and hooks that documents give as JSON for the settings of Claude Code
//! and Codex: finding them, adding them to what the person has, and taking exactly
//! them out again.

pub mod app_home;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{
    Entry, Place,
    by_hand::{Put, place_of},
    quoted, read_doc, same,
    told::{documents, has_hole, name_of},
};
use crate::place::{
    json,
    text::{Pattern, patterns, strip, tail},
};

const EVENTS: [&str; 17] = [
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "Stop",
    "StopFailure",
    "Notification",
    "UserPromptSubmit",
    "SessionStart",
    "SessionEnd",
    "SubagentStop",
    "SubagentStart",
    "PermissionRequest",
    "PreCompact",
    "PostCompact",
    "TaskCreated",
    "TaskCompleted",
    "TeammateIdle",
];

patterns! {
    FENCE = r"(?ms)^( *)(`{3,}|~{3,})([^\n]*)\n(.*?)^\1\2";
    INLINE = r"`([^`]{20,600})`";
    COMMENT = r"(?m)^\s*//.*$";
    TRAILING = r",(\s*[}\]])";
    FIELD = r#"^"(?:statusLine|hooks)"\s*:"#;
    CLAUDE = r"\.claude/settings|claude code|\bclaude\b";
    CODEX = r"\.codex/hooks|\bcodex\b";
    GEMINI = r"\.gemini/|\bgemini\b";
    ANTIGRAVITY = r"\bagy\b|antigravity";
    WINDOWS = r"(?i)powershell|pwsh|\.ps1|cmd(?:\.exe)? /c";
    SMALL_SCRIPT = r"\$\(|\|\||&&|;|\|";
    IN_APP = r"~/\.config/herdr-app/";
    IN_APP_MOD = r"~/\.config/herdr-app/mods/([\w.-]+)/";
    /// What stands for something else can have spaces.
    WORDS = r#""[^"]*"|'[^']*'|<[^<>\s][^<>]*>(?=\s|$)|\[[^\[\]]*\](?=\s|$)|\S+"#;
    PROMPT = r"^\s*[$%>]\s+";
    RUNNERS = r"\A(?:node|python3?|bash|sh|bun|/bin/(?:ba)?sh|-\w+|env|uv|run|deno)\z";
    /// They start a whole command here, and not a file or a package.
    NEEDLESS = r"\A(?:node|python3?|bash|sh|bunx?|npx|pnpx|-y|--yes|--hide-in-herdr)\z";
    ASSIGNS = r"^\w+=";
    OWN_COMMAND = r"(?i)\A[<\[](?:your|the|previous|earlier|current|old|existing|my)\b.*[>\]]\z";
    OTHERS_LINE = r"^ccstatusline|/my-status|/your-|existing-status";
    SOME_SCRIPT = r"\.(?:sh|js|mjs|cjs|ts|py|rb|pl)$";
    IN_BRACKETS = r"\A(?:<.*>|\[.*\])\z";
    /// The command stands after it, and it says nothing without one.
    TAKES_ONE = r"\A--(?:then|chain|next|prev(?:ious)?|own|wrap|exec|command|cmd)?\z";
    NOTHING_TAKEN = r"(?:\s+--(?:then|chain|next|prev(?:ious)?|own|wrap|exec|command|cmd)?)*\s*'?~own~'?";
    OF_SYSTEM = r"^/(?:usr|bin|dev)/";
    IN_A_MOD = r"(?:^|/)(mods/[\w-]+/.+)$";
    OURS = r"^(?:\.local/(?:bin|share/[\w.-]+)|bin|\.claude|\.agents|\.codex|\.pi|\.omp|\.gemini|\.config/(?:herdr-core|opencode)|\.herdr[\w-]*)(?:/|$)";
}

/// The owner's own earlier command, in a command that wraps it. In quotes it is one word.
const OWN: &str = "~own~";
const OWN_AS_ONE: &str = "'~own~'";
/// Folders that have another name on each host, in a command.
const HOME: &str = "@home@";
const APP: &str = "@app@";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    /// Its settings, in the home folder.
    pub fn file(self) -> &'static str {
        match self {
            Self::Claude => ".claude/settings.json",
            Self::Codex => ".codex/hooks.json",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    StatusLine,
    Hooks,
}

/// Something to add to an agent's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub agent: Agent,
    pub kind: Kind,
    pub value: Value,
}

/// A setting of the documents, or why it is left out.
pub struct Found {
    pub setting: Setting,
    /// The document it stands in.
    pub file: String,
    pub skip: Option<String>,
}

/// JSON objects in a document with where they start. Comments and trailing commas are
/// allowed, and one without its outer braces.
fn json_in(text: &str) -> Vec<(usize, Value)> {
    let fences = FENCE.all(text);
    let rest = FENCE.replace(text, |groups| " ".repeat(groups.all().len()));
    let inline = INLINE.all(&rest);
    let pieces = fences.iter().map(|one| (one.all().start, one.text(4)));
    let pieces = pieces.chain(inline.iter().map(|one| (one.all().start, one.text(1))));
    let mut out = Vec::new();
    for (at, piece) in pieces {
        let piece = COMMENT.replace(piece, |_| String::new());
        let piece = TRAILING.replace(&piece, |groups| groups.text(1).to_owned());
        let piece = strip(&piece).trim_end_matches(',');
        let whole = if FIELD.is_in(piece) {
            format!("{{{piece}}}")
        } else {
            piece.to_owned()
        };
        let mut start = 0;
        while let Some(open) = whole[start..].find('{') {
            match json::read_at(&whole, start + open) {
                Some((value, end)) => {
                    out.push((at, value));
                    start = end;
                }
                None => start += open + 1,
            }
            if crate::place::text::is_over() {
                return out;
            }
        }
    }
    out
}

fn hooks_of(value: &Value) -> Option<&Map<String, Value>> {
    let is_hooks = |dict: &&Map<String, Value>| {
        !dict.is_empty() && dict.keys().all(|key| EVENTS.contains(&key.as_str()))
    };
    let inner = value.get("hooks").and_then(Value::as_object);
    inner.or(value.as_object()).filter(is_hooks)
}

/// Whose settings a piece of JSON is for: the agent that was named last before it.
fn agent_of(before: &str, value: &Value) -> Option<Agent> {
    let before = tail(before, 900).to_lowercase();
    let last = |pattern: &Pattern| {
        let all = pattern.all(&before);
        all.last().map(|one| one.all().end)
    };
    let (claude, antigravity) = (last(&CLAUDE), last(&ANTIGRAVITY));
    let all = [
        (claude, Some(Agent::Claude)),
        (last(&CODEX), Some(Agent::Codex)),
        (last(&GEMINI), None),
        (antigravity, None),
    ];
    let named = all.iter().filter(|(at, _)| at.is_some()).rev();
    let who = named.max_by_key(|(at, _)| *at);
    let who = who.map_or(Some(Agent::Claude), |(_, agent)| *agent);
    let is_near = antigravity > claude.map(|at| at.saturating_sub(160)) && antigravity.is_some();
    let names_it = || ANTIGRAVITY.is_in(&value.to_string().to_lowercase());
    who.filter(|who| !(*who == Agent::Claude && is_near && names_it()))
}

/// Finds them, with the paths of this installation. A file that a command names and
/// nobody puts in its place yet is added to `puts`.
pub(super) fn find(
    entry: &Entry<'_>,
    mods: &[std::path::PathBuf],
    puts: &mut Vec<Put>,
) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for (file, is_above) in documents(entry.root, &entry.base, mods) {
        if is_above || file.extension().is_some_and(|end| end == "json") {
            continue;
        }
        let text = read_doc(&file);
        for (at, value) in json_in(&text) {
            let line = value
                .get("statusLine")
                .filter(|line| line.get("command").is_some_and(Value::is_string));
            let hooks = hooks_of(&value);
            if line.is_none() && hooks.is_none() {
                continue;
            }
            let Some(agent) = agent_of(&text[..at], &value) else {
                continue;
            };
            let line = line.filter(|_| agent == Agent::Claude);
            let line = line.map(|line| (Kind::StatusLine, line.clone()));
            let hooks = hooks.map(|hooks| (Kind::Hooks, Value::from(hooks.clone())));
            for (kind, value) in line.into_iter().chain(hooks) {
                let is_there = out
                    .iter()
                    .any(|other| other.setting.agent == agent && other.setting.kind == kind);
                if is_there {
                    continue;
                }
                let mut skip = None;
                let mut fixed = |command: &str| {
                    let fixed = command_of(entry, command, kind, puts);
                    fixed.unwrap_or_else(|why| {
                        skip.get_or_insert(why);
                        command.to_owned()
                    })
                };
                let value = match (kind, &value) {
                    (Kind::Hooks, Value::Object(hooks)) => with_commands(hooks, &mut fixed),
                    _ => {
                        let mut line = value.clone();
                        let command = json::text(&line, "command").unwrap_or_default();
                        line["command"] = fixed(command).into();
                        line
                    }
                };
                out.push(Found {
                    setting: Setting { agent, kind, value },
                    file: name_of(&file),
                    skip,
                });
            }
        }
    }
    out
}

/// Hooks with every command given to `fixed`, and nothing that is no command.
fn with_commands(hooks: &Map<String, Value>, fixed: &mut dyn FnMut(&str) -> String) -> Value {
    let mut out = Map::new();
    for (event, groups) in hooks {
        let groups = groups.as_array().into_iter().flatten();
        let groups = groups.filter_map(Value::as_object).map(|group| {
            let mut group = group.clone();
            let hooks = json::list_of(&group, "hooks").iter().filter_map(|hook| {
                let command = json::text(hook, "command")?;
                let mut hook = hook.clone();
                hook["command"] = fixed(command).into();
                Some(hook)
            });
            let hooks: Value = hooks.collect();
            group.insert("hooks".to_owned(), hooks);
            Value::from(group)
        });
        out.insert(event.clone(), groups.collect());
    }
    out.into()
}

/// A command of a document with the paths of this installation, or why it cannot be
/// one.
fn command_of(
    entry: &Entry<'_>,
    command: &str,
    kind: Kind,
    puts: &mut Vec<Put>,
) -> Result<String, String> {
    if WINDOWS.is_in(command) {
        return Err("for Windows".to_owned());
    }
    let hole = || "has a place to fill in".to_owned();
    let command = &*PROMPT.replace(command, |_| String::new());
    if SMALL_SCRIPT.is_in(command) {
        // A small script of its own.
        if has_hole(command) {
            return Err(hole());
        }
        let command = IN_APP_MOD.replace(command, |groups| {
            let name = groups.text(1);
            match entry.own.contains_key(name) || entry.guests.contains_key(name) {
                true => format!("@mod:{name}@/"),
                false => command[groups.all()].to_owned(),
            }
        });
        return Ok(IN_APP.replace(&command, |_| format!("{APP}/")));
    }
    let is_line = kind == Kind::StatusLine;
    let mut out: Vec<String> = Vec::new();
    let mut is_first = true;
    for (at, word) in WORDS.all(command).iter().enumerate() {
        let word = word.text(0);
        let path = word.trim_matches(['"', '\'']);
        let is_program = is_first && !ASSIGNS.is_in(word) && !RUNNERS.is_in(path);
        is_first = is_first && !is_program;
        let is_later = at > 0;
        // A status line has room for one thing that only the person knows: the one that they
        // had. What an option is given is something else.
        let is_given = out.last();
        let is_given = is_given.is_some_and(|last| {
            last.starts_with('-') && !TAKES_ONE.is_in(last) && !NEEDLESS.is_in(last)
        });
        let is_open = || IN_BRACKETS.is_in(path) || has_hole(path);
        let mut is_theirs = || {
            SOME_SCRIPT.is_in(path)
                && matches!(place_of(path), Some(Place::Home(_)))
                && find_file(entry, path, puts).is_none()
        };
        let is_own = OWN_COMMAND.is_in(path)
            || is_later && OTHERS_LINE.is_in(path)
            || is_line && is_later && !is_program && !is_given && (is_open() || is_theirs());
        if is_own && out.is_empty() {
            return Err(hole());
        }
        if is_own && is_line {
            while out.len() > 1 && out.last().is_some_and(|word| NEEDLESS.is_in(word)) {
                out.pop();
            }
            // As one word where the document has it so, or where an option takes it.
            let is_one = word.starts_with(['"', '\''])
                || out
                    .last()
                    .is_some_and(|last| last != "--" && TAKES_ONE.is_in(last));
            out.push(if is_one { OWN_AS_ONE } else { OWN }.to_owned());
            break;
        }
        if is_own {
            while out.last().is_some_and(|word| TAKES_ONE.is_in(word)) {
                out.pop();
            }
            continue;
        }
        let head = path.split('/').next().unwrap_or_default();
        let is_path = path.contains('/')
            && !OF_SYSTEM.is_in(path)
            && !path.starts_with('-')
            && !head.contains('=');
        if is_path {
            if let Some(file) = find_file(entry, path, puts) {
                out.push(file);
                continue;
            }
            if is_program || place_of(path).is_none() {
                return Err(format!("{path} is not part of the entry"));
            }
        }
        if has_hole(path) {
            return Err(hole());
        }
        let word = if path == "python" { "python3" } else { word };
        out.push(word.to_owned());
    }
    Ok(out.join(" "))
}

/// The file a path of the documents means here: one of a mod, one the owner is told to
/// copy, or the entry's file of that name.
fn find_file(entry: &Entry<'_>, path: &str, puts: &mut Vec<Put>) -> Option<String> {
    let place = place_of(path);
    let name = path.rsplit('/').next().unwrap_or_default();
    let of_mod = |place: Option<Place>| match place? {
        Place::Mod(name, rest) => Some(format!("@mod:{name}@/{rest}")),
        _ => None,
    };
    if let Some(Place::App(rest)) = &place
        && let Some(file) = of_mod(entry.in_a_mod(&format!("/{rest}")))
    {
        return Some(file);
    }
    let shown = |place: &Place| match place {
        Place::Home(rest) => Some((HOME, rest.clone())),
        Place::App(rest) => Some((APP, rest.clone())),
        _ => None,
    };
    if let Some((top, rest)) = place.as_ref().and_then(shown) {
        let is_put = puts
            .iter()
            .filter_map(|put| shown(&put.to))
            .any(|(of, to)| of == top && (to == rest || rest.starts_with(&format!("{to}/"))));
        if is_put {
            return Some(format!("{top}/{rest}"));
        }
    }
    let slashed = path.replace('\\', "/");
    if let Some(groups) = IN_A_MOD.groups(&slashed)
        && let Some(file) = of_mod(entry.in_a_mod(&format!("/{}", groups.text(1))))
    {
        return Some(file);
    }
    if !matches!(place, Some(Place::Home(_))) {
        let folders = entry.own.iter().chain(&entry.guests);
        let mut hits = folders.flat_map(|(of, folder)| {
            let files = super::programs::tree(folder, 8).into_iter();
            let files = files.filter(|file| file.file_name().is_some_and(|file| file == name));
            files.map(move |file| {
                let rest = crate::place::files::below(&file, folder);
                format!("@mod:{of}@/{rest}")
            })
        });
        if let (Some(only), None) = (hits.next(), hits.next()) {
            return Some(only);
        }
    }
    let end = format!("/{name}");
    let inside = format!("{}/", entry.path);
    let own = entry.files.iter().filter(|file| {
        let is_near = entry.path.is_empty() || file.starts_with(&inside) || !file.contains('/');
        (*file == name || file.ends_with(&end)) && is_near
    });
    let own = own.min_by_key(|file| file.len())?;
    let (to, shown) = match &place {
        Some(Place::App(rest)) => (place.clone()?, format!("{APP}/{rest}")),
        Some(Place::Home(rest)) if OURS.is_in(rest) => (place.clone()?, format!("{HOME}/{rest}")),
        None => {
            let rest = format!("data/{name}");
            let shown = format!("{APP}/{rest}");
            (Place::App(rest), shown)
        }
        _ => return None,
    };
    puts.push(Put {
        from: Place::Repository(own.clone()),
        to,
        line: format!("a command names {path}"),
    });
    Some(shown)
}

/// The value with this host's folders in its commands. `mods` gives the folder of a mod
/// by its name in the entry.
pub fn filled(value: &Value, home: &str, app: &str, mods: &dyn Fn(&str) -> String) -> Value {
    let of_mod = Pattern::new(r"@mod:([^@]+)@");
    match value {
        Value::String(text) => {
            let text = text.replace(HOME, &quoted(home)).replace(APP, &quoted(app));
            of_mod
                .replace(&text, |groups| quoted(&mods(groups.text(1))))
                .into()
        }
        Value::Array(list) => list
            .iter()
            .map(|value| filled(value, home, app, mods))
            .collect(),
        Value::Object(dict) => dict
            .iter()
            .map(|(key, value)| (key.clone(), filled(value, home, app, mods)))
            .collect(),
        other => other.clone(),
    }
}

/// What came in, to take exactly that out again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Added {
    pub value: Value,
    /// The status line that was there before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// The text of a script that runs both status lines, for the entry's own folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub both: Option<String>,
}

/// Adds a setting, whose folders are [`filled`] in, to what is there. An earlier status
/// line keeps working beside the new one or is started by it, through a script at `both`.
/// Nothing if it is there already.
pub fn add(all: &mut Map<String, Value>, kind: Kind, value: &Value, both: &str) -> Option<Added> {
    match kind {
        Kind::StatusLine => {
            let before = all
                .get("statusLine")
                .filter(|line| line.is_object())
                .cloned();
            let had = before.as_ref().and_then(|line| json::text(line, "command"));
            let new = json::text(value, "command")?;
            let alone = alone(new);
            if had.is_some_and(|had| had.contains(&*alone) || had.contains(both)) {
                return None;
            }
            let mut script = None;
            let run = format!("sh {}", quoted(both));
            let command = match had {
                None => alone,
                Some(had) if new.contains(OWN) => {
                    // Some commands want one word and some want several, so the line of
                    // the person, which can be anything, stands in a script. It is not
                    // about the iPad's window.
                    script = Some(format!(
                        "#!/bin/sh\n# The status line that was there before. The one of an entry starts it.\nunset HERDR_APP_HOME\n{had}\n"
                    ));
                    let as_one = new.replace(OWN_AS_ONE, &quoted(&run));
                    as_one.replace(OWN, &run)
                }
                Some(had) => {
                    script = Some(format!(
                        "#!/bin/sh\n# Claude Code knows one status line. This one hands its input to both.\nin=$(cat)\nprintf '%s' \"$in\" | {{ {had}\n}}\nprintf '%s' \"$in\" | {{ {new}\n}}\n"
                    ));
                    run
                }
            };
            let mut value = value.clone();
            value["command"] = command.into();
            all.insert("statusLine".to_owned(), value.clone());
            Some(Added {
                value,
                before,
                both: script,
            })
        }
        Kind::Hooks => {
            let hooks = all
                .entry("hooks")
                .or_insert_with(|| Map::new().into())
                .as_object_mut()?;
            let mut added = Map::new();
            for (event, groups) in value.as_object()? {
                let there = hooks.get(event).map(Value::to_string).unwrap_or_default();
                let groups = groups.as_array().into_iter().flatten();
                let new = groups.cloned().map(|mut group| {
                    for hook in group["hooks"].as_array_mut().into_iter().flatten() {
                        let command = json::text(hook, "command").unwrap_or_default();
                        hook["command"] = alone(command).into();
                    }
                    group
                });
                let is_new = |group: &Value| {
                    let commands = json::list(group, "hooks").iter();
                    let mut commands = commands.filter_map(|hook| hook.get("command"));
                    commands.any(|command| !there.contains(&command.to_string()))
                };
                let new: Vec<Value> = new.filter(is_new).collect();
                if new.is_empty() {
                    continue;
                }
                let list = hooks
                    .entry(event.clone())
                    .or_insert_with(|| Value::Array(Vec::new()));
                list.as_array_mut()?.extend(new.iter().cloned());
                added.insert(event.clone(), new.into());
            }
            (!added.is_empty()).then(|| Added {
                value: added.into(),
                ..Added::default()
            })
        }
    }
}

/// A command that wraps another one, without that.
fn alone(command: &str) -> String {
    strip(&NOTHING_TAKEN.replace(command, |_| String::new())).to_owned()
}

/// The line before ours, with what somebody else set in ours since.
fn line_before(before: &Value, ours: &Value, now: &Value) -> Value {
    let mut line = before.clone();
    for (key, value) in now.as_object().into_iter().flatten() {
        if key != "command" && ours.get(key) != Some(value) {
            line[key.as_str()] = value.clone();
        }
    }
    line
}

/// Takes one hook with each of these commands out, the last one of them, where
/// somebody changed what is around them.
fn take_hooks(there: &mut Vec<Value>, group: &Value) {
    for command in json::list(group, "hooks")
        .iter()
        .filter_map(|hook| hook.get("command"))
    {
        let is_ours = |hook: &Value| hook.get("command") == Some(command);
        let found = there.iter().enumerate().rev().find_map(|(at, other)| {
            let hooks = json::list(other, "hooks");
            Some((at, hooks.iter().rposition(is_ours)?))
        });
        let Some((at, hook)) = found else {
            continue;
        };
        if let Some(Value::Array(hooks)) = there[at].get_mut("hooks") {
            hooks.remove(hook);
            if hooks.is_empty() {
                there.remove(at);
            }
        }
    }
}

/// Takes out what [`add`] brought, as far as it is still there.
pub fn take_out(all: &mut Map<String, Value>, kind: Kind, added: &Added) {
    match kind {
        Kind::StatusLine => {
            let command = added.value.get("command");
            let now = all.get("statusLine").cloned().unwrap_or_default();
            if command.is_none() || now.get("command") != command {
                return;
            }
            match &added.before {
                Some(before) => {
                    let line = line_before(before, &added.value, &now);
                    all.insert("statusLine".to_owned(), line);
                }
                None => drop(all.shift_remove("statusLine")),
            }
        }
        Kind::Hooks => {
            let Some(Value::Object(hooks)) = all.get_mut("hooks") else {
                return;
            };
            for (event, groups) in added.value.as_object().into_iter().flatten() {
                if let Some(Value::Array(there)) = hooks.get_mut(event) {
                    for group in groups.as_array().into_iter().flatten() {
                        match there.iter().rposition(|other| same(other, group)) {
                            Some(at) => drop(there.remove(at)),
                            None => take_hooks(there, group),
                        }
                    }
                }
                if hooks
                    .get(event)
                    .is_some_and(|there| !json::is_true(Some(there)))
                {
                    hooks.shift_remove(event);
                }
            }
            if hooks.is_empty() {
                all.shift_remove("hooks");
            }
        }
    }
}

#[cfg(test)]
#[path = "settings/line_tests.rs"]
mod tests;
