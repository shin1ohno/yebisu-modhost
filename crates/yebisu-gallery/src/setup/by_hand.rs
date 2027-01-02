//! What documents leave to the owner's hands beside package commands: a script of the
//! repository to run, a file to put somewhere, a Python environment to make.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::{
    Entry, Place, read_doc,
    told::{documents, folder_for, has_hole},
};
use crate::{
    place::{
        files::below,
        text::{self, Pattern, literal, patterns, strip},
    },
    tools::{clean, is_shell, split},
};

const SETUP: &str = r"install|set-?up|bootstrap|(?:fetch|download|get)(?:\.(?:sh|py|mjs|js)\b|[-_](?:bin|binary|binaries|release|helpers?|tools?|deps|models?|assets|or-build))|provision|register|enable|activate|\binit\b|configure|link-|-link";

patterns! {
    SETS_UP = format!("(?i){SETUP}");
    ONLY_SETS_UP = format!(r"(?i)\A(?:{SETUP})\z");
    NOT = r"(?i)uninstall|--remove|--undo|--revert|--dry|--print|--list|--status|--check|--help|--version|--update|\s(?:remove|update|status|doctor|check|test|path|verify|list)\b";
    NOT_FILE = r"(?i)uninstall|remove|\btests?\b|\.test\.|check|doctor|render|preview|record|screenshot|capture|verify|lint|bench|demo|update|release|package\b|sync|\bdev\b|build-assets";
    RUN = r#"^(?:\w+=\S*\s+)*(?:(bash|sh|zsh|node|bun run|bun|deno run|python(?:3(?:\.\d+)?)?|uv run)\s+(?:-[A-Za-z]+\s+)*)?("[^"]+"|'[^']+'|[^\s"';|&<>]*(?:<[^>\s]+>)?[^\s"';|&<>]*)((?:\s+[^;|&<>]*(?:<[^>]*>[^;|&<>]*)*)?)$"#;
    OURS = r"^(?:\.local/(?:bin|share/[\w.-]+)|bin|\.claude|\.agents|\.codex|\.pi|\.omp|\.gemini|\.config/(?:herdr-core|opencode)|\.herdr[\w-]*)(?:/|$)";
    OURS_ALONE = r"\A(?:\.local/(?:bin|share/[\w.-]+)|bin|\.claude|\.agents|\.codex|\.pi|\.omp|\.gemini|\.config/(?:herdr-core|opencode)|\.herdr[\w-]*)/?\z";
    PLACED = r"^(?:mods|layouts|themes|backgrounds)(?:/|$)|^(?:keys|settings)\.json$";
    WORDS = r"(?i)\b(?:cop(?:y|ies)|put|place|install|sym-?link|link|drop|move)\b|复制|拷贝|放到|コピー|복사|скопир|\bcopi(?:a|ar|e)\b|\bkopier";
    LEADS_TO = r"\b(?:in|to|into|as|at|under|on)\b|到|に|へ|→|->|em|para|nach|в";

    CLAUDE_HOME = r"\$\{CLAUDE_(?:CONFIG_DIR|HOME)(?::-[^}]*)?\}|\$CLAUDE_CONFIG_DIR";
    CONFIG_HOME = r"\$\{XDG_CONFIG_HOME(?::-[^}]*)?\}|\$XDG_CONFIG_HOME";
    HERDR_HOME = r"(?i)\$\{HERDR_(?:APP_)?HOME(?::-[^}]*)?\}|\$HERDR_(?:APP_)?HOME|<(?:the )?(?:herdr )?app[ _-]?(?:home|folder)>|<herdr[ _-]?(?:app[ _-]?)?(?:home|folder)>";
    USER_HOME = r"(?i)^(?:\$\{?HOME\}?|<(?:your )?home>|%USERPROFILE%|(?:[A-Za-z]:)?/(?:home|Users)/(?:<[^>]*>|[\w.-]+))(?:(/)|$)";
    SYSTEM_BIN = r"^(?:~/)?(?:/usr/local/bin|/opt/homebrew/bin)(?:(/)|$)";
    IN_APP = r"(?:^|/)\.config/herdr-app(?:/(.*))?$";
    IN_SOME_APP = r"^(?:.*/)?herdr-app/((?:mods|data|scripts|bin|tools|hooks)/.*)$";
    HERE = r"^(?:\$\{?PWD\}?|\$\(pwd\)|\.|<[^>]*>|/path/to(?:/[\w-]+)?|/tmp/[\w.-]+)/";
    APP_HOME = r"(?i)<(?:the |your )?(?:herdr[ _-]?(?:app[ _-]?)?|app[ _-]?)(?:home|folder|dir(?:ectory)?)>";
    FENCE = r"(?ms)^( *)(`{3,}|~{3,})([^\n]*)\n(.*?)^\1\2";
    JOINED = r"\\\n\s*";
    INLINE = r"`([^`\n]{4,300})`";
    NAMED = r"`([^`\n]{2,200})`";
    IN_A_MOD = r"(?:^|/)mods/([\w-]+)/(.+)$";
    IS_CALLED = r"^(?:\./|~/|\$|<)";
    IS_SCRIPT = r"/[\w-]+\.(?:sh|py|mjs|cjs|js)$";
    CAN_RUN = r"\.(sh|bash|py|mjs|cjs|js|ts)$|/[\w-]+$|^[\w-]+$";
    OWN_NAME = r"^[<\[](?:the )?(?:mod|name|entry|pack|package|folder|piece|item|mod-name|layout)[\w -]*[>\]]$";
    MAY_BE = r"^\[[^\]]*\]$";
    TO_FILL_IN = r"^[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+$";
    COPIES = r"^(?:cp|ln|install|rsync)\s";
    PARAGRAPHS = r"\n\s*\n|\n\s*(?:[-*]|\d+[.)])\s|(?<=[.!?;])\s";
    MAKES_VENV = r"^(?:uv venv|python(?:3(?:\.\d+)?)? -m venv)\b(.*)$";
    FILLS_VENV = r"\bpip\b.* install\b|\buv pip install\b|-m pip install\b";
    FROM_A_FILE = r"\s(?:-r|-e|--requirement|--editable)\s*\S|\s\.(?:\[|\s|$)";
    INSTALLS = r"^(?:install|setup)\b";
    SPACES = r"\s+";
}

/// A command of the documents with where it stands.
pub struct Line {
    pub file: PathBuf,
    /// The document's folder in the repository.
    folder: String,
    /// The piece of code it is in.
    block: Option<usize>,
    pub command: String,
    pub is_above: bool,
}

/// All commands of the documents, those of folders above the entry too.
pub fn lines(entry: &Entry<'_>, mods: &[PathBuf]) -> Vec<Line> {
    let mut out = Vec::new();
    for (file, is_above) in documents(entry.root, &entry.base, mods) {
        if file.extension().is_some_and(|end| end == "json") {
            continue;
        }
        let text = APP_HOME.replace(&read_doc(&file), |_| "~/.config/herdr-app".to_owned());
        let folder = below(file.parent().unwrap_or(entry.root), entry.root);
        let mut add = |block, command: String| {
            out.push(Line {
                file: file.clone(),
                folder: folder.clone(),
                block,
                command,
                is_above,
            });
        };
        for (at, fence) in FENCE.all(&text).into_iter().enumerate() {
            if !is_shell(fence.text(3)) {
                continue;
            }
            let code = JOINED.replace(fence.text(4), |_| " ".to_owned());
            for line in code.split('\n').map(clean) {
                if !line.is_empty() && !line.starts_with('#') {
                    split(&line)
                        .into_iter()
                        .for_each(|part| add(Some(at), part));
                }
            }
        }
        let running = FENCE.replace(&text, |_| String::new());
        for code in INLINE.all(&running) {
            split(code.text(1))
                .into_iter()
                .for_each(|part| add(None, part));
        }
    }
    out
}

fn bare(text: &str) -> &str {
    strip(text).trim_matches(['"', '\''])
}

/// A path as documents write it, in Herdr's folder or in the home folder.
pub fn place_of(path: &str) -> Option<Place> {
    let path = bare(path).replace('\\', "/");
    let path = CLAUDE_HOME.replace(&path, |_| "~/.claude".to_owned());
    let path = CONFIG_HOME.replace(&path, |_| "~/.config".to_owned());
    let path = HERDR_HOME.replace(&path, |_| "~/.config/herdr-app".to_owned());
    let path = USER_HOME.replace(&path, |groups| format!("~{}", groups.text(1)));
    let path = SYSTEM_BIN.replace(&path, |groups| format!("~/.local/bin{}", groups.text(1)));
    if path.split('/').any(|part| part == "..") {
        return None;
    }
    if let Some(groups) = IN_APP.groups(&path).or_else(|| IN_SOME_APP.groups(&path)) {
        return Some(Place::App(groups.text(1).to_owned()));
    }
    Some(Place::Home(path.strip_prefix("~/")?.to_owned()))
}

impl Entry<'_> {
    pub fn has_folder(&self, path: &str) -> bool {
        let start = format!("{path}/");
        let mut below = self.files.range(start.clone()..);
        below.next().is_some_and(|file| file.starts_with(&start))
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains(path) || self.has_folder(path)
    }

    /// A file of a mod of this entry.
    pub fn in_a_mod(&self, path: &str) -> Option<Place> {
        let groups = IN_A_MOD.groups(path)?;
        let (name, rest) = (groups.text(1), groups.text(2));
        let folder = self.own.get(name).or_else(|| self.guests.get(name))?;
        let is_safe = !rest.split('/').any(|part| part == "..");
        (is_safe && folder.join(rest).is_file())
            .then(|| Place::Mod(name.to_owned(), rest.to_owned()))
    }

    /// What a document's path names: a file or folder of the repository, or one of a
    /// mod.
    fn source(&self, path: &str, folder: &str) -> Option<Place> {
        match place_of(path) {
            Some(Place::App(rest)) => {
                return self
                    .in_a_mod(&format!("/{rest}"))
                    .or_else(|| self.inside(&rest));
            }
            Some(_) => return None,
            None => {}
        }
        let path = HERE.replace(bare(path), |_| String::new());
        let path = path.trim_start_matches("./").trim_end_matches('/');
        let is_odd = path.starts_with(['/', '~', '-', '$']);
        if path.is_empty() || is_odd || path.split('/').any(|part| part == "..") {
            return None;
        }
        let short = path.split_once('/').map(|(_, rest)| rest);
        for base in [folder, &self.path, ""] {
            for path in [Some(path), short].into_iter().flatten() {
                let path = match base {
                    "" => path.to_owned(),
                    base => format!("{base}/{path}"),
                };
                if self.has(&path) {
                    return Some(Place::Repository(path));
                }
            }
        }
        None
    }

    /// A file of a mod that is not here by that name, in the entry's own folder or
    /// anywhere in the repository.
    fn inside(&self, rest: &str) -> Option<Place> {
        let rest = rest.trim_end_matches('/');
        let own = match self.path.as_str() {
            "" => rest.to_owned(),
            path => format!("{path}/{rest}"),
        };
        if self.has(&own) {
            return Some(Place::Repository(own));
        }
        let end = format!("/{rest}");
        let hits = self.files.iter().filter(|file| file.ends_with(&end));
        let best = hits.min_by_key(|file| file.len())?;
        Some(Place::Repository(best.clone()))
    }
}

/// A script that the documents tell the owner to run.
pub struct Script {
    pub file: Place,
    pub args: Vec<String>,
    /// The program that runs it, if the documents name one.
    pub by: String,
    pub is_told: bool,
    /// It runs in Herdr's folder.
    pub is_from_home: bool,
    /// The documents mean this entry, and not the whole set above it.
    pub is_own: bool,
}

type Rank = (bool, bool, bool, bool, std::cmp::Reverse<usize>);

pub fn scripts(entry: &Entry<'_>, lines: &[Line]) -> Vec<Script> {
    let me = entry.path.rsplit('/').next().unwrap_or_default();
    let mut out: BTreeMap<Place, (Rank, Script)> = BTreeMap::new();
    for line in lines {
        let command = line.command.as_str();
        let Some(groups) = RUN.groups(command) else {
            continue;
        };
        if NOT.is_in(command) || !SETS_UP.is_in(command) {
            continue;
        }
        let by = groups.text(1);
        let file = groups.text(2).trim_matches(['"', '\'']);
        let args: Vec<&str> = groups.text(3).split_whitespace().collect();
        let first = args.first().copied().unwrap_or_default();
        let name = file.rsplit('/').next().unwrap_or_default();
        let is_asked = SETS_UP.is_in(first);
        let is_script =
            !by.is_empty() || IS_CALLED.is_in(file) || IS_SCRIPT.is_in(file) && is_asked;
        if NOT_FILE.is_in(name) && !ONLY_SETS_UP.is_in(first) || !is_script {
            continue;
        }
        let Some(place) = entry.source(file, &line.folder) else {
            continue;
        };
        let place = match place {
            Place::Repository(path) => match entry.in_a_mod(&format!("/{path}")) {
                // Of its own mod: there, not in the repository.
                Some(place) => place,
                None if place_of(file).is_some() => continue,
                None if !entry.files.contains(&path) => continue,
                None => Place::Repository(path),
            },
            place => place,
        };
        let (Place::Repository(path) | Place::Mod(_, path)) = &place else {
            continue;
        };
        let is_setup = SETS_UP.is_in(path.rsplit('/').next().unwrap_or_default());
        if !CAN_RUN.is_in(path) || !is_setup && !is_asked {
            continue;
        }
        let args = args.into_iter().map(|arg| {
            let is_me = !me.is_empty() && OWN_NAME.is_in(arg);
            if is_me { me.to_owned() } else { arg.to_owned() }
        });
        let args: Vec<String> = args.filter(|arg| !MAY_BE.is_in(arg)).collect();
        let is_open = args
            .iter()
            .any(|arg| TO_FILL_IN.is_in(arg) || has_hole(arg));
        if is_open || has_hole(command) && !file.contains('<') && me.is_empty() {
            continue;
        }
        let is_mine = !me.is_empty() && command.contains(me);
        let is_repository = matches!(place, Place::Repository(_));
        if line.is_above && is_repository && !me.is_empty() && !is_mine {
            let start = entry.path.split('/').next().unwrap_or_default();
            let is_tool = path.matches('/').count() >= 2 && !path.starts_with(&format!("{start}/"));
            // A tool of the repository with an installer of its own, or a second call
            // for the whole set.
            if is_tool || !entry.path.contains('/') && args.is_empty() && out.contains_key(&place) {
                continue;
            }
        }
        let rank = (
            !is_repository,
            is_mine,
            !line.is_above,
            !args.iter().any(|arg| arg.starts_with("--force")),
            std::cmp::Reverse(args.len()),
        );
        if out.get(&place).is_some_and(|(other, _)| *other >= rank) {
            continue;
        }
        let script = Script {
            file: place.clone(),
            args,
            by: by.split(' ').next().unwrap_or_default().to_owned(),
            is_told: is_asked || !is_repository,
            is_from_home: file.starts_with("mods/"),
            is_own: !line.is_above || is_mine,
        };
        out.insert(place, (rank, script));
    }
    let mut all: Vec<(Rank, Script)> = out.into_values().collect();
    all.sort_by_key(|one| std::cmp::Reverse(one.0));
    all.into_iter().map(|(_, script)| script).collect()
}

/// A file or folder to put somewhere.
#[derive(Clone, Debug, PartialEq)]
pub struct Put {
    pub from: Place,
    pub to: Place,
    /// The words that ask for it.
    pub line: String,
}

/// The words of a command, without the quotes around them.
fn words(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    out.extend(word);
    quote.is_none().then_some(out)
}

struct Puts<'a> {
    entry: &'a Entry<'a>,
    out: Vec<Put>,
}

impl Puts<'_> {
    fn add(&mut self, from: Place, to: &str, line: &str, is_many: bool, is_said: bool) {
        let Some(target) = place_of(to) else {
            return;
        };
        let (is_home, path) = match &target {
            Place::Home(path) => (true, path),
            Place::App(path) => (false, path),
            _ => return,
        };
        let is_wrong = if is_home {
            !OURS.is_in(path)
        } else {
            path.is_empty() || PLACED.is_in(path)
        };
        let (Place::Repository(source) | Place::Mod(_, source)) = &from else {
            return;
        };
        if is_wrong || has_hole(&to.replace("<home>", "")) {
            return;
        }
        let last = |path: &str| {
            path.trim_end_matches('/')
                .rsplit('/')
                .next()
                .map(str::to_owned)
        };
        let (name, base) = (
            last(path).unwrap_or_default(),
            last(source).unwrap_or_default(),
        );
        let is_folder = matches!(from, Place::Repository(_)) && !self.entry.files.contains(source);
        let collects = [
            "bin",
            "skills",
            "hooks",
            "commands",
            "agents",
            "extensions",
            "scripts",
            "plugins",
        ];
        let is_into = is_many
            || bare(to).ends_with('/') && !(is_folder && name == base)
            || collects.contains(&name.as_str());
        let rest = match is_into {
            true => format!("{}/{base}", path.trim_end_matches('/')),
            false => path.trim_end_matches('/').to_owned(),
        };
        let low = base.to_lowercase();
        let is_placed = ["mods", "layouts", "themes", "keys.json", "mod.json"];
        let for_windows = [".ps1", ".cmd", ".bat", ".exe"];
        if is_placed.contains(&base.as_str())
            || for_windows.iter().any(|end| low.ends_with(end))
            || INSTALLS.is_in(&base) && !rest.contains("bin")
        {
            return;
        }
        let end = |path: &str| {
            Path::new(path)
                .extension()
                .map(|end| end.to_string_lossy().into_owned())
        };
        let is_other = is_said && !is_into && !is_folder && end(&rest) != end(&base);
        if is_other && !rest.contains("/bin/") || is_folder && OURS_ALONE.is_in(&rest) {
            return;
        }
        let to = if is_home {
            Place::Home(rest)
        } else {
            Place::App(rest)
        };
        if !self.out.iter().any(|other| other.to == to) {
            let line = line.to_owned();
            self.out.push(Put { from, to, line });
        }
    }

    fn command(&mut self, line: &Line) {
        let Some(words) = words(&line.command) else {
            return;
        };
        let plain: Vec<&String> = words
            .iter()
            .zip(words.iter().skip(1))
            .filter(|(before, word)| {
                !word.starts_with('-') && !["-m", "-o", "-g"].contains(&before.as_str())
            })
            .map(|(_, word)| word)
            .collect();
        let Some((to, from)) = plain.split_last() else {
            return;
        };
        for word in from {
            let is_glob = word.contains('*');
            let is_many = plain.len() > 2 || is_glob;
            if !is_glob {
                if let Some(source) = self.entry.source(word, &line.folder) {
                    self.add(source, to, &line.command, is_many, false);
                }
                continue;
            }
            let any = literal(word).replace(r"\*", ".*");
            let base = literal(&self.entry.path);
            let any = Pattern::new(format!(r"\A(?:{base}/)?{any}\z"));
            let hits = self.entry.files.iter().filter(|file| any.is_in(file));
            let hits: Vec<String> = hits.take(20).cloned().collect();
            for hit in hits {
                self.add(Place::Repository(hit), to, &line.command, true, false);
            }
        }
    }

    /// "Copy `a` to `b`."
    fn sentence(&mut self, sentence: &str, folder: &str) {
        let spans = NAMED.all(sentence);
        for (one, other) in spans.iter().zip(spans.iter().skip(1)) {
            let (a, b) = (one.all(), other.all());
            let between = &sentence[a.end..b.start];
            let verbs = WORDS.all(&sentence[..a.start]);
            let is_near = verbs
                .last()
                .is_some_and(|verb| a.start - verb.all().end <= 40);
            let is_asked = is_near
                && between.len() <= 40
                && !between.contains('.')
                && LEADS_TO.is_in(between)
                && !COPIES.is_in(one.text(1));
            let to = other.text(1);
            if is_asked
                && to.contains('/')
                && let Some(source) = self.entry.source(one.text(1), folder)
            {
                let line = SPACES.replace(strip(sentence), |_| " ".to_owned());
                self.add(source, to, text::head(&line, 200), false, true);
            }
        }
    }
}

/// Files that the owner puts into the home folder or Herdr's: `cp`, `ln` and
/// `install` lines, and sentences.
pub fn copies(entry: &Entry<'_>, lines: &[Line], mods: &[PathBuf]) -> Vec<Put> {
    let mut puts = Puts {
        entry,
        out: Vec::new(),
    };
    for line in lines
        .iter()
        .filter(|line| !line.is_above && COPIES.is_in(&line.command))
    {
        puts.command(line);
    }
    for (file, is_above) in documents(entry.root, &entry.base, mods) {
        if is_above || file.extension().is_some_and(|end| end == "json") {
            continue;
        }
        let text = APP_HOME.replace(&read_doc(&file), |_| "~/.config/herdr-app".to_owned());
        let text = FENCE.replace(&text, |_| "\n\n".to_owned());
        let folder = below(file.parent().unwrap_or(entry.root), entry.root);
        for sentence in PARAGRAPHS.split(&text) {
            if sentence.len() <= 900 && WORDS.is_in(sentence) {
                puts.sentence(sentence, &folder);
            }
        }
    }
    puts.out
}

/// A Python environment that the documents make in the home folder.
pub struct Environment {
    /// As the documents write its folder.
    pub name: String,
    /// The lines that make it and fill it.
    pub lines: Vec<String>,
    /// The folder they have to run in when they name a file of the repository.
    pub folder: Option<PathBuf>,
}

pub fn environments(entry: &Entry<'_>, lines: &[Line]) -> Vec<Environment> {
    let mut out: Vec<(Option<usize>, &str, Environment)> = Vec::new();
    for line in lines.iter().filter(|line| !line.is_above) {
        let command = line.command.as_str();
        let made = MAKES_VENV.groups(command).filter(|_| !has_hole(command));
        let name = made.as_ref().and_then(|groups| {
            let mut words = groups.text(1).split_whitespace();
            words.find(|word| place_of(word).is_some())
        });
        if let Some(name) = name {
            if !out.iter().any(|(_, _, other)| other.name == name) {
                let environment = Environment {
                    name: name.to_owned(),
                    lines: vec![command.to_owned()],
                    folder: None,
                };
                out.push((line.block, &line.folder, environment));
            }
            continue;
        }
        for (block, _, environment) in &mut out {
            let bin = format!("{}/bin/", environment.name.trim_end_matches('/'));
            let is_same = block.is_some() && *block == line.block;
            let fills = is_same && command.contains(&bin) && FILLS_VENV.is_in(command);
            if fills && !environment.lines.iter().any(|other| other == command) {
                environment.lines.push(command.to_owned());
            }
        }
    }
    let all = out.into_iter().map(|(_, folder, mut environment)| {
        let fills = environment.lines.get(1..).unwrap_or_default().join(" ");
        if FROM_A_FILE.is_in(&fills) {
            let folder = entry.root.join(folder);
            let folder = folder_for(&fills, &folder, entry.root, &entry.base);
            environment.folder = Some(folder);
        }
        environment
    });
    all.filter(|environment| environment.lines.len() > 1)
        .collect()
}
