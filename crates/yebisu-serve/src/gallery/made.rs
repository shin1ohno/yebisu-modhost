//! Finding what the steps of an entry made: files for its mods, programs, and what
//! they left in their home folder. A step can make anything, so nothing here follows a
//! link, looks at more than so many names, or goes on once somebody stops the entry.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use yebisu_gallery::{install::Made, is_same, remove};

use yebisu_gallery::setup::settings::app_home::IPADS;

use super::{
    entry::Look,
    in_app::{self, MOST_FILES},
    journal::{text_there, there},
    runner::Runner,
    setup::SEEDS,
    without::Without,
    written::Written,
};
use crate::{Error, Result, places::Places};

/// Herdr's folder in an entry's own home folder, the same as in the person's. The usual
/// path leads there, for scripts that do not ask.
pub const APP: &str = IPADS;
/// Herdr's own programs. Nobody else is called so.
pub const HERDRS: [&str; 4] = ["hc", "herdr", "herdr-app", "herdr-core"];
/// Names that are looked at after the steps of one entry.
const MOST_NAMES: usize = 300_000;
/// Files and folders of a script that go into the home folder.
const MOST_LEFT: usize = 400;
/// What steps leave in a home folder that is no part of what they install for the user,
/// or is found in another way.
const NO_RESULT: [&str; 28] = [
    ".bash_history",
    ".bun",
    ".cache",
    ".cargo",
    ".config/configstore",
    ".config/go",
    ".config/herdr-app",
    ".config/yebisu",
    ".deno",
    ".local/bin",
    ".local/include",
    ".local/lib/cmake",
    ".local/lib/node_modules",
    ".local/lib/pkgconfig",
    ".local/lib64",
    ".local/share/bun",
    ".local/share/man",
    ".local/share/pnpm",
    ".local/share/uv",
    ".node-gyp",
    ".npm",
    ".npmrc",
    ".pki",
    ".pnpm-store",
    ".rustup",
    "gems",
    "go",
    "python",
];
/// The same for each version of Python.
const OF_PYTHON: &str = ".local/lib/python";
/// Folders where programs keep settings and what they have to remember. What is in one
/// that is not large comes as files, so that nothing is lost of what is written there.
const KEPT_THERE: [&str; 3] = [".config/", ".local/share/", ".local/state/"];
/// Downloads that only the steps needed.
const DOWNLOADS: [&str; 10] = [
    ".bun/install/cache",
    ".cache",
    ".cargo/git",
    ".cargo/registry",
    ".local/share/uv/cache",
    ".node-gyp",
    ".npm",
    ".pnpm-store",
    "go/pkg",
    ".rustup/tmp",
];
/// Where programs land.
pub(super) const BINS: [&str; 7] = [
    ".local/bin",
    ".cargo/bin",
    ".bun/bin",
    ".deno/bin",
    "go/bin",
    "python/bin",
    ".local/share/bun/bin",
];

/// Folders that others put things into too. They become real ones in the home folder,
/// and only what is in them leads to the entry: what comes in later is the person's,
/// and nobody removes it.
const SHARED: [&str; 52] = [
    ".agents",
    ".agents/skills",
    ".claude",
    ".claude/agents",
    ".claude/commands",
    ".claude/hooks",
    ".claude/output-styles",
    ".claude/plugins",
    ".claude/skills",
    ".codex",
    ".codex/prompts",
    ".codex/skills",
    ".config",
    ".config/autostart",
    ".config/environment.d",
    ".config/fish",
    ".config/fish/completions",
    ".config/fish/conf.d",
    ".config/fish/functions",
    ".config/opencode",
    ".config/opencode/agent",
    ".config/opencode/command",
    ".config/opencode/plugin",
    ".config/opencode/plugins",
    ".config/opencode/skills",
    ".config/systemd",
    ".config/systemd/user",
    ".gemini",
    ".gemini/commands",
    ".gemini/extensions",
    ".gemini/skills",
    ".local",
    ".local/lib",
    ".local/share",
    ".local/share/applications",
    ".local/share/bash-completion",
    ".local/share/bash-completion/completions",
    ".local/share/fonts",
    ".local/share/icons",
    ".local/state",
    ".omp",
    ".pi",
    ".pi/agent",
    ".pi/agent/extensions",
    ".pi/agent/prompts",
    ".pi/agent/skills",
    ".ssh",
    "Library",
    "Library/Application Support",
    "Library/Fonts",
    "Library/LaunchAgents",
    "bin",
];

/// A file or folder that the steps left in their home folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Left {
    /// Its path in the home folder of the steps. Where that is in the person's,
    /// [`Places::real`] knows.
    pub path: String,
    /// The person has such a file, and the script changed its copy.
    pub is_change: bool,
}

/// Everything that was found.
#[derive(Debug, Default)]
pub struct Found {
    pub made: Made,
    /// Programs by their name.
    pub programs: BTreeMap<String, PathBuf>,
    pub left: Vec<Left>,
    /// There was more in the home folder than that.
    pub is_more: bool,
    /// What they wrote into Herdr's folder and is not taken over, with the reason.
    pub not_taken: Vec<String>,
}

/// Whether others put things into this folder of a home folder too.
pub fn is_shared(path: &str) -> bool {
    SHARED.contains(&path)
}

/// Whether something at this path of a home folder is written to by who uses it. A folder
/// of its own there with a dot is one of a program too, be it an agent that nobody here
/// knows.
pub fn is_kept_there(path: &str) -> bool {
    let first = path.split('/').next().unwrap_or_default();
    let is_own = first.starts_with('.') && !is_shared(first);
    is_own || KEPT_THERE.iter().any(|folder| path.starts_with(folder))
}

/// Whether a path of the home folder leads into the folder of an entry.
pub fn leads_to_entry(path: &Path, setups: &Path) -> bool {
    let real = path.canonicalize().ok().zip(setups.canonicalize().ok());
    real.is_some_and(|(path, setups)| path.starts_with(setups))
}

/// One look at what the steps of an entry made.
pub struct Search<'a> {
    /// Of the version whose steps ran.
    pub(super) folder: &'a Path,
    /// Of its entry, with the list of what the version before put where.
    entry: &'a Path,
    pub(super) look: &'a Look,
    pub(super) places: &'a Places,
    runner: &'a Runner,
    names: usize,
}

impl<'a> Search<'a> {
    pub fn new(
        folder: &'a Path,
        entry: &'a Path,
        look: &'a Look,
        places: &'a Places,
        runner: &'a Runner,
    ) -> Self {
        Self {
            folder,
            entry,
            look,
            places,
            runner,
            names: 0,
        }
    }

    /// What is in a folder, and whether that is a folder itself. A link is none.
    pub(super) fn names(&mut self, folder: &Path) -> Result<Vec<(String, PathBuf, bool)>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            self.names += 1;
            if self.names > MOST_NAMES {
                let text = format!("they made more than {MOST_NAMES} files and folders");
                return Err(Error::Refused(text));
            }
            if self.names.is_multiple_of(256) && self.runner.is_ended() {
                return Err(Error::Refused("it was stopped".to_owned()));
            }
            let is_folder = entry.file_type()?.is_dir();
            if let Ok(name) = entry.file_name().into_string() {
                out.push((name, entry.path(), is_folder));
            }
        }
        Ok(out)
    }

    pub fn find(mut self) -> Result<Found> {
        let (folder, look) = (self.folder, self.look);
        let home = folder.join("home");
        for name in DOWNLOADS {
            remove(&home.join(name))?;
        }
        in_app::bring_together(&home)?;
        let mut found = Found::default();
        for (name, of) in &look.plan.mods {
            let made = home.join(APP).join("mods").join(name);
            let mut files = self.new_in(&made, &of.folder)?;
            for lost in &of.lacks {
                if !files.contains_key(lost)
                    && let Some(path) = self.find_made(name, lost)?
                {
                    files.insert(lost.clone(), path);
                }
            }
            if !files.is_empty() {
                found.made.insert(name.clone(), files);
            }
        }
        for bin in BINS {
            for (name, path) in programs_in(&home.join(bin)) {
                found.programs.entry(name).or_insert(path);
            }
        }
        for (name, path) in &found.programs {
            beside_mods(look, name, path, &mut found.made);
        }
        // What the version before put there is not the person's, and goes before this
        // one comes in.
        let person = Without::new(self.entry);
        found.left = self.left(&home, &person)?;
        let mut app = self.in_app(&home, &person)?;
        found.left.append(&mut app.left);
        found.not_taken = app.not_taken;
        found.left.sort_by(|one, other| one.path.cmp(&other.path));
        found.is_more = found.left.len() > MOST_LEFT;
        found.left.truncate(MOST_LEFT);
        Ok(found)
    }

    /// New files and folders, and copies of the person's files that changed. Once there
    /// are too many, the rest is left out.
    fn left(&mut self, home: &Path, person: &Without) -> Result<Vec<Left>> {
        let setups = self.places.setups();
        let mut out = Vec::new();
        let mut open = vec![String::new()];
        while let Some(below) = open.pop() {
            for (name, made, is_folder) in self.names(&home.join(&below))? {
                let path = match below.as_str() {
                    "" => name,
                    below => format!("{below}/{name}"),
                };
                if NO_RESULT.contains(&path.as_str()) || path.starts_with(OF_PYTHON) {
                    continue;
                }
                // Scripts keep what was there before beside it.
                let is_beside = |seed: &str| {
                    let rest = path.strip_prefix(seed);
                    rest.is_some_and(|rest| rest.starts_with(['.', '~', '-']))
                };
                if SEEDS.into_iter().any(is_beside) {
                    continue;
                }
                let real = self.places.home.join(&path);
                let is_new = !person.is_there(&real);
                let is_open = match is_new {
                    true if is_folder && is_kept_there(&path) => {
                        is_shared(&path) || self.counts(&made)? <= MOST_FILES
                    }
                    true => is_shared(&path),
                    false => person.is_folder(&real) && !leads_to_entry(&real, &setups),
                };
                if is_folder && is_open {
                    open.push(path);
                    continue;
                }
                if is_new && is_folder && !self.has_file(&made)?
                    || person.has_same(&real, &Written::from(made))
                {
                    continue;
                }
                let seen = self.folder.join("seen").join(&path);
                let is_change = !is_new && SEEDS.contains(&path.as_str()) && seen.exists();
                out.push(Left { path, is_change });
            }
            if out.len() > MOST_LEFT {
                break;
            }
        }
        Ok(out)
    }

    pub(super) fn has_file(&mut self, folder: &Path) -> Result<bool> {
        let mut open = vec![folder.to_owned()];
        while let Some(folder) = open.pop() {
            for (_, path, is_folder) in self.names(&folder)? {
                if !is_folder {
                    return Ok(true);
                }
                open.push(path);
            }
        }
        Ok(false)
    }

    /// Files and folders that are not in `old`, or are other ones there.
    fn new_in(&mut self, made: &Path, old: &Path) -> Result<BTreeMap<String, PathBuf>> {
        let mut out = BTreeMap::new();
        if !made.is_dir() {
            return Ok(out);
        }
        let mut open = vec![String::new()];
        while let Some(below) = open.pop() {
            for (name, path, is_folder) in self.names(&made.join(&below))? {
                let below = match below.as_str() {
                    "" => name,
                    below => format!("{below}/{name}"),
                };
                let old = old.join(&below);
                if is_folder && old.is_dir() {
                    open.push(below);
                } else if !(is_same_file(&path, &old) || is_same_link(&path, &old)) {
                    out.insert(below, path);
                }
            }
        }
        Ok(out)
    }

    /// A file a build made in the copy of the repository that a mod imports.
    fn find_made(&mut self, name: &str, lost: &str) -> Result<Option<PathBuf>> {
        let Some(of) = self.look.plan.mods.get(name) else {
            return Ok(None);
        };
        let work = match &of.repository {
            Some(repository) => {
                let others = self.folder.join("others");
                others.join(repository.replace('/', "__"))
            }
            None => self.folder.join("work"),
        };
        let own = of.folder.strip_prefix(&of.root).unwrap_or(Path::new(""));
        let direct = work.join(own).join(lost);
        if direct.is_file() {
            return Ok(Some(direct));
        }
        let end = Path::new(name).join(lost);
        let mut open = vec![(work, 0)];
        while let Some((folder, depth)) = open.pop() {
            for (name, path, is_folder) in self.names(&folder)? {
                let is_skipped = ["node_modules", ".git", "target"].contains(&name.as_str());
                if is_folder && !is_skipped && depth < 8 {
                    open.push((path, depth + 1));
                } else if !is_folder && path.ends_with(&end) {
                    return Ok(Some(path));
                }
            }
        }
        Ok(None)
    }
}

/// Two plain files with the same bytes. Folders are never compared: a link can lead to
/// one without an end.
pub fn is_same_file(one: &Path, other: &Path) -> bool {
    let length = |path: &Path| {
        let about = fs::metadata(path).ok().filter(fs::Metadata::is_file);
        about.map(|about| about.len())
    };
    length(one).is_some() && length(one) == length(other) && is_same(one, other).unwrap_or(false)
}

fn is_same_link(one: &Path, other: &Path) -> bool {
    let to = fs::read_link(one).ok();
    to.is_some() && to == fs::read_link(other).ok()
}

/// The programs in a folder by their names.
fn programs_in(bin: &Path) -> Vec<(String, PathBuf)> {
    let entries = fs::read_dir(bin).into_iter().flatten().flatten();
    let mut out: Vec<(String, PathBuf)> = entries
        .filter_map(|entry| {
            let path = entry.path();
            let about = fs::metadata(&path).ok()?;
            let is_program = about.is_file() && about.permissions().mode() & 0o111 != 0;
            let name = entry.file_name().into_string().ok()?;
            let is_other = !HERDRS.contains(&name.as_str());
            (is_program && is_other).then_some((name, path))
        })
        .collect();
    out.sort();
    out
}

fn code_of(look: &Look, name: &str) -> String {
    let files = look.plan.mods.get(name).map(|of| of.files.files());
    let files = files.into_iter().flatten().filter(|file| {
        let end = file.below.extension().and_then(|end| end.to_str());
        ["js", "mjs", "cjs", "sh", "py", "json"].contains(&end.unwrap_or_default())
    });
    let texts = files.filter_map(|file| there(&file.path).ok()?);
    let texts: Vec<_> = texts
        .map(|text| String::from_utf8_lossy(&text).into_owned())
        .collect();
    texts.join("\n")
}

/// The programs that have to lie in the person's own folder for them: all where a mod looks
/// for them there, and those that Herdr's list of programs names, or a mod that starts
/// something in a terminal. Herdr's core does that, which does not know where those of the
/// entries lie. `built` is the folder of the version.
pub fn wanted_in_bin<'n>(
    look: &Look,
    built: &Path,
    names: impl Iterator<Item = &'n String>,
) -> BTreeSet<&'n str> {
    const LIST: &str = "programs.json";
    let codes = look.plan.mods.keys().map(|name| code_of(look, name));
    let mut codes: Vec<String> = codes.collect();
    let is_local = codes.iter().any(|code| {
        code.contains(".local/bin") || code.contains("\".local\"") || code.contains("'.local'")
    });
    codes.retain(|code| code.contains("argv"));
    let lists = [look.plan.base.clone(), built.join("home").join(APP)];
    let lists = lists.iter().map(|folder| text_there(&folder.join(LIST)));
    codes.extend(lists.filter_map(|text| text.ok().flatten()));
    let is_started = |name: &str| {
        let mut words = ['"', '\'', '`']
            .into_iter()
            .flat_map(|quote| [quote, ' '].map(|end| format!("{quote}{name}{end}")));
        words.any(|word| codes.iter().any(|code| code.contains(&word)))
    };
    names
        .map(String::as_str)
        .filter(|name| is_local || is_started(name))
        .collect()
}

/// Many mods look for their helper in their own folder `bin`, by a name with the
/// system's. The one that was built is linked there too.
fn beside_mods(look: &Look, program: &str, path: &Path, made: &mut Made) {
    let ends: &[&str] = if cfg!(target_os = "macos") {
        &[
            "",
            "-darwin-arm64",
            "-darwin-aarch64",
            "-macos-arm64",
            "-macos",
            "-darwin",
            "-aarch64-apple-darwin",
        ]
    } else if cfg!(target_arch = "aarch64") {
        &[
            "",
            "-linux-arm64",
            "-linux-aarch64",
            "-linux",
            "-aarch64-unknown-linux-gnu",
        ]
    } else {
        &[
            "",
            "-linux-amd64",
            "-linux-x86_64",
            "-linux-x64",
            "-linux",
            "-x86_64-unknown-linux-gnu",
            "-x86_64-unknown-linux-musl",
        ]
    };
    for (name, of) in &look.plan.mods {
        let code = code_of(look, name);
        let is_wanted = code.contains(program)
            && ["/bin/", "\"bin\"", "'bin'", "`bin`", "/bin`", "bin/"]
                .iter()
                .any(|part| code.contains(part));
        if !is_wanted {
            continue;
        }
        for end in ends {
            let file = format!("bin/{program}{end}");
            if !of.folder.join(&file).exists() {
                let files = made.entry(name.clone()).or_default();
                files.entry(file).or_insert_with(|| path.to_owned());
            }
        }
    }
}
