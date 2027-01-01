//! What an entry needs beside its files: its steps are run once after the approval,
//! what they make goes to its mods and into the home folder, and goes again with the
//! entry.
//!
//! Each entry has a folder in `setups`: `work` with a copy of its repository, `home`,
//! which its steps take for the home folder, `log.txt`, and `journal.json` with what was
//! put into the person's own folders.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use yebisu_gallery::{
    copy_all,
    install::{Made, Record},
    is_same,
    place::slug,
    read_json, remove,
    setup::{Place, Setting, Step, Work, settings},
    shorten,
    tools::Programs,
    write_json,
};
use yebisu_scene_wire::{GalleryStep, GalleryStepState};

use super::{
    difference::difference,
    entry::Look,
    journal::{Journal, settled, there},
    merge::merged,
    runner::{Job, Runner},
};
use crate::{Result, places::Places};

/// Herdr's folder in an entry's own home folder. Scripts that do not ask take this one.
const APP: &str = ".config/herdr-app";

/// Files of the person that a script may add to. It gets copies. What it writes over
/// any other file it never saw, so the person's stays.
const SEEDS: [&str; 12] = [
    ".claude/CLAUDE.md",
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".codex/AGENTS.md",
    ".codex/config.toml",
    ".codex/hooks.json",
    ".config/opencode/AGENTS.md",
    ".config/opencode/opencode.json",
    ".gemini/GEMINI.md",
    ".gemini/settings.json",
    ".pi/agent/AGENTS.md",
    ".pi/agent/settings.json",
];
/// Folders whose being there tells a script that the person has the agent.
const AGENTS: [&str; 8] = [
    ".agents",
    ".claude",
    ".codex",
    ".config",
    ".config/opencode",
    ".gemini",
    ".local",
    ".pi",
];
/// What steps leave in a home folder that is no part of what they install for the user,
/// or is found in another way.
const NO_RESULT: [&str; 26] = [
    ".bash_history",
    ".bun",
    ".cache",
    ".cargo",
    ".config/configstore",
    ".config/go",
    ".config/herdr-app",
    ".deno",
    ".local/bin",
    ".local/include",
    ".local/lib",
    ".local/lib64",
    ".local/share/bun",
    ".local/share/man",
    ".local/share/pnpm",
    ".local/share/uv",
    ".local/state",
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
const BINS: [&str; 7] = [
    ".local/bin",
    ".cargo/bin",
    ".bun/bin",
    ".deno/bin",
    "go/bin",
    "python/bin",
    ".local/share/bun/bin",
];

/// What came of a step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    pub is_ok: bool,
    pub text: String,
}

/// A file or folder that the steps left in their home folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Left {
    /// Its path in a home folder.
    path: String,
    /// The person has such a file, which would change.
    is_change: bool,
}

/// A file of the person as it is and as a script wants it.
struct Changed {
    id: String,
    old: String,
    new: String,
}

/// What the steps of one version of an entry came to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Done {
    /// The hash of the steps.
    steps: String,
    outcomes: Vec<Outcome>,
    /// Whether what they made was looked at to the end.
    is_gathered: bool,
    pub made: Made,
    /// Programs by their name.
    programs: BTreeMap<String, PathBuf>,
    left: Vec<Left>,
}

/// A change to a file of the person that waits for a yes.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// Names exactly this change.
    pub id: String,
    /// Of the step it belongs to; nothing if a script made it.
    step: Option<usize>,
    path: PathBuf,
    difference: String,
}

pub struct Setups {
    places: Places,
    /// Where the person's programs are.
    here: Programs,
    pub runner: Runner,
}

fn hash_of(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let hash = hash.finalize();
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The hash that an approval of this content names, with the changes it shows.
pub fn hash_with(content: &str, changes: &[&Pending]) -> String {
    if changes.is_empty() {
        return content.to_owned();
    }
    let all = changes
        .iter()
        .flat_map(|one| [one.id.as_bytes(), one.difference.as_bytes()]);
    let all: Vec<&[u8]> = [content.as_bytes()].into_iter().chain(all).collect();
    hash_of(&all)
}

fn text_of(path: &Path) -> Option<String> {
    let bytes = there(path).ok()??;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

impl Setups {
    pub fn new(places: &Places, here: Programs, runner: Runner) -> Self {
        Self {
            places: places.clone(),
            here,
            runner,
        }
    }

    pub fn folder(&self, key: &str) -> PathBuf {
        let hash = hash_of(&[key.as_bytes()]);
        let name = format!("{}-{}", slug(key, 60), &hash[..10]);
        self.places.setups().join(name)
    }

    fn done(&self, key: &str) -> Done {
        read_json(&self.folder(key).join("done.json")).unwrap_or_default()
    }

    /// What the steps of this very version made. Nothing if they did not run.
    pub fn made(&self, key: &str, look: &Look) -> Made {
        let done = self.done(key);
        if done.steps == look.setup.hash() {
            done.made
        } else {
            Made::new()
        }
    }

    /// Where a file of a step is now.
    fn source(&self, look: &Look, place: &Place) -> Option<PathBuf> {
        match place {
            Place::Repository(path) => Some(look.root.join(path)),
            Place::Mod(name, path) => Some(look.plan.mods.get(name)?.folder.join(path)),
            _ => None,
        }
    }

    fn target(&self, place: &Place) -> Option<PathBuf> {
        match place {
            Place::Home(path) => Some(self.places.home.join(path)),
            Place::App(path) => Some(self.places.app.join(path)),
            _ => None,
        }
    }

    /// The setting with the folders of this host; `names` has the mods' names in the app.
    fn filled(&self, setting: &Setting, names: &dyn Fn(&str) -> String) -> Value {
        let app = self.places.app.to_string_lossy();
        let home = self.places.home.to_string_lossy();
        let of_mod = |name: &str| {
            let folder = self.places.app.join("mods").join(names(name));
            folder.to_string_lossy().into_owned()
        };
        settings::filled(&setting.value, &home, &app, &of_mod)
    }

    /// The changes to files that the person has, as they would be made now. Nothing once
    /// they are made.
    pub fn pending(&self, key: &str, look: &Look) -> Result<Vec<Pending>> {
        let folder = self.folder(key);
        let mut out = Vec::new();
        let is_applied = !Journal::open(&folder)?.is_empty();
        for (at, step) in look.setup.steps.iter().enumerate() {
            if is_applied {
                break;
            }
            let Some((path, id, difference)) = self.change(&folder, look, &step.work) else {
                continue;
            };
            out.push(Pending {
                id,
                step: Some(at),
                path,
                difference,
            });
        }
        let done = self.done(key);
        if done.steps != look.setup.hash() {
            return Ok(out);
        }
        for left in done.left.iter().filter(|left| left.is_change) {
            if let Some(change) = self.changed(&folder, &left.path) {
                out.push(Pending {
                    id: change.id,
                    step: None,
                    path: self.places.home.join(&left.path),
                    difference: difference(&change.old, &change.new),
                });
            }
        }
        Ok(out)
    }

    /// What a script's change of its copy means for the file as it is now.
    fn changed(&self, folder: &Path, path: &str) -> Option<Changed> {
        let seen = text_of(&folder.join("seen").join(path))?;
        let made = text_of(&folder.join("home").join(path))?;
        let old = text_of(&self.places.home.join(path))?;
        let id = |more: &str| {
            let parts = ["left", path, &seen, &made, more];
            hash_of(&parts.map(str::as_bytes))
        };
        Some(match merged(&seen, &made, &old) {
            Ok(new) => Changed {
                id: id(""),
                new: new?,
                old,
            },
            // All of it goes, so what goes is part of the approval.
            Err(new) => Changed {
                id: id(&old),
                new,
                old,
            },
        })
    }

    /// How a step would change a file that is there.
    fn change(&self, folder: &Path, look: &Look, work: &Work) -> Option<(PathBuf, String, String)> {
        match work {
            Work::Run { .. } => None,
            Work::Copy { from, to } => {
                let (from, path) = (self.source(look, from)?, self.target(to)?);
                let (new, old) = (text_of(&from)?, text_of(&path)?);
                // All of it goes, so what goes is part of the approval.
                let name = path.as_os_str().as_encoded_bytes();
                let id = hash_of(&[b"copy", name, old.as_bytes(), new.as_bytes()]);
                (new != old).then(|| (path, id, difference(&old, &new)))
            }
            Work::Setting(setting) => {
                let path = self.places.home.join(setting.agent.file());
                let value = self.filled(setting, &str::to_owned);
                let both = folder.join("both-status-lines.sh");
                let settled = settled(&path, setting.kind, &value, &both).ok()??;
                settled.old.as_ref()?;
                let id = serde_json::to_string(setting).ok()?;
                Some((path, hash_of(&[id.as_bytes()]), settled.difference()))
            }
        }
    }

    /// The steps for the person, with their state.
    pub fn shown(&self, key: &str, look: &Look, pending: &[Pending]) -> Vec<GalleryStep> {
        let done = self.done(key);
        let is_done = done.steps == look.setup.hash() && !look.setup.steps.is_empty();
        let applied = Journal::open(&self.folder(key)).is_ok_and(|journal| !journal.is_empty());
        let steps = look.setup.steps.iter().enumerate().map(|(at, step)| {
            let outcome = done.outcomes.get(at).filter(|_| is_done);
            let waits = pending.iter().find(|one| one.step == Some(at));
            let mut shown = GalleryStep {
                title: shorten(&step.title, 300),
                why: shorten(&step.why, 400),
                difference: waits.map(|one| one.difference.clone()).unwrap_or_default(),
                ..GalleryStep::default()
            };
            match &step.work {
                Work::Run { script, folder, .. } => {
                    shown.command.clone_from(script);
                    shown.folder = folder.shown();
                }
                Work::Copy { to, .. } => shown.file = to.shown(),
                Work::Setting(setting) => {
                    shown.file = format!("~/{}", setting.agent.file());
                    if waits.is_none() {
                        let value = self.filled(setting, &str::to_owned);
                        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
                        shown.difference = difference("", &text);
                    }
                }
            }
            shown.state = match (&step.work, outcome) {
                (Work::Run { .. }, Some(outcome)) if outcome.is_ok => GalleryStepState::Done,
                (Work::Run { .. }, Some(_)) => GalleryStepState::Failed,
                (Work::Copy { .. } | Work::Setting(_), _) if applied => GalleryStepState::Done,
                _ => GalleryStepState::Waiting,
            };
            shown.outcome = outcome.map(|one| one.text.clone()).unwrap_or_default();
            shown
        });
        let mut steps: Vec<GalleryStep> = steps.collect();
        let asks = pending.iter().filter(|one| one.step.is_none());
        steps.extend(asks.map(|one| GalleryStep {
            title: "Change a file of yours as its script asks".to_owned(),
            why: "The script got a copy of this file and changed that.".to_owned(),
            file: match one.path.strip_prefix(&self.places.home) {
                Ok(path) => format!("~/{}", path.display()),
                Err(_) => one.path.display().to_string(),
            },
            difference: one.difference.clone(),
            state: GalleryStepState::Asks,
            ..GalleryStep::default()
        }));
        steps
    }

    /// Runs the commands of an entry, once: those that worked never run again for the
    /// same version. None of them keeps the entry from opening.
    pub fn run(&self, key: &str, look: &Look, say: &dyn Fn(&str)) -> Result<()> {
        let folder = self.folder(key);
        let hash = look.setup.hash();
        let mut done = self.done(key);
        let is_same = done.steps == hash;
        let is_whole = done.is_gathered && done.outcomes.iter().all(|outcome| outcome.is_ok);
        if !look.setup.has_commands() || is_same && is_whole {
            return Ok(());
        }
        if !is_same {
            done = Done {
                steps: hash,
                ..Done::default()
            };
            self.clear(&folder)?;
            self.fill(&folder, look)?;
        }
        let count = look.setup.steps.len();
        let mut outcomes = Vec::new();
        for (at, step) in look.setup.steps.iter().enumerate() {
            let before = done.outcomes.get(at).filter(|outcome| outcome.is_ok);
            if let Some(before) = before {
                outcomes.push(before.clone());
                continue;
            }
            if self.runner.is_ended() {
                return Ok(());
            }
            say(&format!("{} ({} of {count})", step.title, at + 1));
            outcomes.push(self.step(&folder, look, step, say)?);
        }
        if self.runner.is_ended() {
            return Ok(());
        }
        // What failed is told, whatever becomes of the rest.
        (done.outcomes, done.is_gathered) = (outcomes, false);
        let file = folder.join("done.json");
        write_json(&file, &done)?;
        say("Looking at what the steps made");
        self.collect(&folder, look, &mut done)?;
        done.is_gathered = true;
        Ok(write_json(&file, &done)?)
    }

    fn step(&self, folder: &Path, look: &Look, step: &Step, say: &dyn Fn(&str)) -> Result<Outcome> {
        let fine = |text: String| Outcome { is_ok: true, text };
        let Work::Run {
            script,
            folder: place,
            time,
            provides,
        } = &step.work
        else {
            return Ok(fine(String::new()));
        };
        if let Some(name) = provides.iter().find(|name| self.here.has(name)) {
            return Ok(fine(format!("{name} is on this host already.")));
        }
        let at = match place {
            Place::Repository(path) => folder.join("work").join(path),
            Place::Other(repository, path) => {
                let name = repository.replace('/', "__");
                folder.join("others").join(name).join(path)
            }
            Place::Mod(name, path) => {
                self.bring_mod(folder, look, name)?;
                folder
                    .join("home")
                    .join(APP)
                    .join("mods")
                    .join(name)
                    .join(path)
            }
            Place::App(path) => {
                for name in look.plan.mods.keys() {
                    self.bring_mod(folder, look, name)?;
                }
                folder.join("home").join(APP).join(path)
            }
            Place::Home(path) => folder.join("home").join(path),
        };
        let home = folder.join("home");
        let job = Job {
            script,
            folder: &at,
            home: &home,
            app: &home.join(APP),
            log: &folder.join("log.txt"),
            time: Duration::from_secs(*time),
            never: &folder.join("never"),
        };
        Ok(match self.runner.run(&job, say) {
            Ok(()) => fine(String::new()),
            Err(why) => Outcome {
                is_ok: false,
                text: shorten(&why, 2000),
            },
        })
    }

    /// The copies that the steps work with.
    fn fill(&self, folder: &Path, look: &Look) -> Result<()> {
        copy_all(&look.root, &folder.join("work"))?;
        for of in look.plan.mods.values() {
            let Some(repository) = &of.repository else {
                continue;
            };
            let to = folder.join("others").join(repository.replace('/', "__"));
            if !to.exists() {
                copy_all(&of.root, &to)?;
            }
        }
        let home = folder.join("home");
        fs::create_dir_all(home.join(APP).join("mods"))?;
        for name in AGENTS {
            if self.places.home.join(name).is_dir() {
                fs::create_dir_all(home.join(name))?;
            }
        }
        for name in SEEDS {
            if let Some(bytes) = there(&self.places.home.join(name)).ok().flatten() {
                yebisu_gallery::write(&home.join(name), &bytes)?;
                yebisu_gallery::write(&folder.join("seen").join(name), &bytes)?;
            }
        }
        Ok(())
    }

    /// Puts a mod where a script expects it. Its own files stay as a script made them.
    fn bring_mod(&self, folder: &Path, look: &Look, name: &str) -> Result<()> {
        let to = folder.join("home").join(APP).join("mods").join(name);
        let Some(of) = look.plan.mods.get(name) else {
            return Ok(());
        };
        for file in of.files.files() {
            let to = to.join(&file.below);
            if !to.exists() {
                if let Some(folder) = to.parent() {
                    fs::create_dir_all(folder)?;
                }
                fs::copy(&file.path, to)?;
            }
        }
        Ok(())
    }

    /// Takes away what the steps made, and keeps the journal and what belongs to it.
    fn clear(&self, folder: &Path) -> Result<()> {
        for name in [
            "work",
            "others",
            "home",
            "never",
            "files",
            "new",
            "seen",
            "log.txt",
            "done.json",
        ] {
            remove(&folder.join(name))?;
        }
        Ok(fs::create_dir_all(folder)?)
    }

    /// Finds what the steps made.
    fn collect(&self, folder: &Path, look: &Look, done: &mut Done) -> Result<()> {
        let home = folder.join("home");
        for name in DOWNLOADS {
            remove(&home.join(name))?;
        }
        done.made = Made::new();
        for (name, of) in &look.plan.mods {
            let made = home.join(APP).join("mods").join(name);
            let mut files = BTreeMap::new();
            new_in(&made, &of.folder, "", &mut files)?;
            for lost in &of.lacks {
                if !files.contains_key(lost)
                    && let Some(path) = find_made(folder, look, name, lost)
                {
                    files.insert(lost.clone(), path);
                }
            }
            if !files.is_empty() {
                done.made.insert(name.clone(), files);
            }
        }
        done.programs = BTreeMap::new();
        for bin in BINS {
            for (name, path) in programs_in(&home.join(bin)) {
                done.programs.entry(name).or_insert(path);
            }
        }
        for (name, path) in &done.programs {
            beside_mods(look, name, path, &mut done.made)?;
        }
        done.left = Vec::new();
        self.find_left(&home, "", &mut done.left)?;
        done.left.sort_by(|one, other| one.path.cmp(&other.path));
        Ok(())
    }

    /// New files and folders, and copies of the person's files that changed.
    fn find_left(&self, home: &Path, below: &str, out: &mut Vec<Left>) -> Result<()> {
        for entry in fs::read_dir(home.join(below))? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let path = match below {
                "" => name,
                below => format!("{below}/{name}"),
            };
            if NO_RESULT.contains(&path.as_str()) || out.len() >= 200 {
                continue;
            }
            let real = self.places.home.join(&path);
            let is_folder = entry.file_type()?.is_dir();
            if real.symlink_metadata().is_err() {
                if !is_folder || has_file(&entry.path()) {
                    out.push(Left {
                        path,
                        is_change: false,
                    });
                }
            } else if is_folder {
                self.find_left(home, &path, out)?;
            } else if real.is_file() && !is_same(&entry.path(), &real).unwrap_or(true) {
                out.push(Left {
                    is_change: SEEDS.contains(&path.as_str()),
                    path,
                });
            }
        }
        Ok(())
    }

    /// Puts the entry's files into the person's folders, as far as they were approved.
    /// `record` has the names its mods got. Returns what the person should know.
    pub fn apply(
        &self,
        key: &str,
        look: &Look,
        record: &Record,
        allowed: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        let folder = self.folder(key);
        if look.setup.steps.is_empty() {
            return Ok(Vec::new());
        }
        fs::create_dir_all(&folder)?;
        let pending = self.pending(key, look)?;
        let is_allowed = |id: Option<&Pending>| id.is_none_or(|one| allowed.contains(&one.id));
        let mut journal = Journal::open(&folder)?;
        let mut notes = Vec::new();
        let names = |name: &str| {
            let of = record.mods.get(name);
            of.map_or_else(|| name.to_owned(), |of| of.to.clone())
        };
        for (at, step) in look.setup.steps.iter().enumerate() {
            let waits = pending.iter().find(|one| one.step == Some(at));
            if !is_allowed(waits) {
                continue;
            }
            let put = match &step.work {
                Work::Run { .. } => continue,
                Work::Copy { from, to } => {
                    let from = self.source(look, from);
                    let Some((from, to)) = from.zip(self.target(to)) else {
                        continue;
                    };
                    self.copy(&mut journal, &folder, &from, &to)
                }
                Work::Setting(setting) => {
                    let path = self.places.home.join(setting.agent.file());
                    journal.settle(&path, setting.kind, &self.filled(setting, &names))
                }
            };
            if let Err(error) = put {
                notes.push(format!("{}: {error}", step.title));
            }
        }
        let done = self.done(key);
        if done.steps == look.setup.hash() {
            notes.extend(self.put_made(&mut journal, &folder, look, &done, allowed)?);
            let failed = look.setup.steps.iter().zip(&done.outcomes);
            let failed = failed.filter(|(_, outcome)| !outcome.is_ok);
            notes.extend(failed.map(|(step, outcome)| {
                let log = folder.join("log.txt");
                format!(
                    "{} did not work. {} All it said is in {}.",
                    step.title,
                    outcome.text,
                    log.display()
                )
            }));
        }
        Ok(notes)
    }

    fn copy(&self, journal: &mut Journal, folder: &Path, from: &Path, to: &Path) -> Result<bool> {
        if !from.is_dir() {
            return journal.put(to, from);
        }
        // A folder is kept in the entry's own one.
        let name = to.file_name().unwrap_or_default();
        let own = folder.join("files").join(name);
        remove(&own)?;
        copy_all(from, &own)?;
        journal.link(to, &own)
    }

    fn put_made(
        &self,
        journal: &mut Journal,
        folder: &Path,
        look: &Look,
        done: &Done,
        allowed: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        let names_local = names_local_bin(look);
        for (name, path) in &done.programs {
            journal.link(&self.places.programs().join(name), path)?;
            if names_local {
                journal.link(&self.places.home.join(".local/bin").join(name), path)?;
            }
        }
        for left in &done.left {
            let (from, to) = (
                folder.join("home").join(&left.path),
                self.places.home.join(&left.path),
            );
            if left.is_change {
                let change = self.changed(folder, &left.path);
                if let Some(change) = change.filter(|one| allowed.contains(&one.id)) {
                    let new = folder.join("new").join(&left.path);
                    yebisu_gallery::write(&new, change.new.as_bytes())?;
                    journal.put(&to, &new)?;
                }
            } else if !journal.link(&to, &from)? && !fs::read_link(&to).is_ok_and(|to| to == from) {
                notes.push(format!(
                    "{} was there already and stays as it is. The one that a script made is {}.",
                    to.display(),
                    from.display()
                ));
            }
        }
        Ok(notes)
    }

    /// Takes everything out of the person's folders again.
    pub fn undo(&self, key: &str) -> Result<Vec<String>> {
        let folder = self.folder(key);
        if !folder.exists() {
            return Ok(Vec::new());
        }
        Journal::open(&folder)?.undo()
    }

    /// Undoes what entries left whose mods are not in the app.
    pub fn undo_others(&self, loaded: &dyn Fn(&str) -> bool, keys: &[String]) -> Result<()> {
        let loaded: BTreeSet<PathBuf> = keys
            .iter()
            .filter(|key| loaded(key))
            .map(|key| self.folder(key))
            .collect();
        for entry in fs::read_dir(self.places.setups()).into_iter().flatten() {
            let folder = entry?.path();
            if !loaded.contains(&folder) {
                Journal::open(&folder)?.undo()?;
            }
        }
        Ok(())
    }

    /// Forgets an entry. `is_clean` says that nothing of the person's is only here.
    pub fn forget(&self, key: &str, is_clean: bool) -> Result<()> {
        let folder = self.folder(key);
        if is_clean {
            return Ok(remove(&folder)?);
        }
        self.clear(&folder)
    }

    /// Whether Python programs of mods need to hear of the entry's packages.
    pub fn has_python(&self, key: &str) -> bool {
        self.folder(key).join("home/python").is_dir()
    }
}

/// The folders with Python packages of all entries, for the window.
pub fn python_folders(places: &Places) -> Vec<PathBuf> {
    let all = fs::read_dir(places.setups())
        .into_iter()
        .flatten()
        .flatten();
    let all = all.map(|entry| entry.path().join("home/python"));
    let mut all: Vec<PathBuf> = all.filter(|path| path.is_dir()).collect();
    all.sort();
    all
}

fn has_file(folder: &Path) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.into_iter().any(|entry| {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        !is_folder || has_file(&entry.path())
    })
}

/// Files and folders that are not in `old`, or are other ones there.
fn new_in(made: &Path, old: &Path, below: &str, out: &mut BTreeMap<String, PathBuf>) -> Result<()> {
    if !made.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(made)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let (path, old) = (entry.path(), old.join(&name));
        let below = match below {
            "" => name,
            below => format!("{below}/{name}"),
        };
        if path.is_dir() && old.is_dir() {
            new_in(&path, &old, &below, out)?;
        } else if !old.exists() || path.is_file() && !is_same(&path, &old).unwrap_or(true) {
            out.insert(below, path);
        }
    }
    Ok(())
}

/// A file a build made in the copy of the repository that a mod imports.
fn find_made(folder: &Path, look: &Look, name: &str, lost: &str) -> Option<PathBuf> {
    let of = look.plan.mods.get(name)?;
    let work = match &of.repository {
        Some(repository) => folder.join("others").join(repository.replace('/', "__")),
        None => folder.join("work"),
    };
    let own = of.folder.strip_prefix(&of.root).ok()?;
    let direct = work.join(own).join(lost);
    if direct.is_file() {
        return Some(direct);
    }
    let end = Path::new(name).join(lost);
    let mut open = vec![(work, 0)];
    while let Some((folder, depth)) = open.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let skipped = ["node_modules", ".git", "target"];
            let is_skipped = skipped.iter().any(|name| path.ends_with(name));
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if !is_skipped && depth < 8 {
                    open.push((path, depth + 1));
                }
            } else if path.ends_with(&end) {
                return Some(path);
            }
        }
    }
    None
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
            // Nobody but Herdr is called so.
            let is_other = !["herdr", "herdr-app", "herdr-core", "hc"].contains(&name.as_str());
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
    let texts: Vec<String> = files.filter_map(|file| text_of(&file.path)).collect();
    texts.join("\n")
}

/// Whether the code looks for programs in the person's own folder for them.
fn names_local_bin(look: &Look) -> bool {
    let mut names = look.plan.mods.keys();
    names.any(|name| {
        let code = code_of(look, name);
        code.contains(".local/bin") || code.contains("\".local\"") || code.contains("'.local'")
    })
}

/// Many mods look for their helper in their own folder `bin`, by a name with the
/// system's. The one that was built is linked there too.
fn beside_mods(look: &Look, program: &str, path: &Path, made: &mut Made) -> Result<()> {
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
    Ok(())
}
