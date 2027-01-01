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
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use yebisu_gallery::{
    copy_all,
    install::{Made, Record},
    place::slug,
    read_json, remove,
    setup::{Place, Setting, Step, Work, settings},
    shorten,
    tools::Programs,
    visible, write_json,
};
use yebisu_scene_wire::{GalleryStep, GalleryStepState};

use super::{
    difference::difference,
    entry::Look,
    journal::{Journal, settled, text_there, there},
    made::{APP, Left, Search, is_same_file, is_shared, leads_to_entry, names_local_bin},
    merge::merged,
    runner::{Job, Runner},
};
use crate::{Result, places::Places};

/// The longest difference on a card. What is not shown whole is not done.
const MOST_SHOWN: usize = 16_000;

/// Files of the person that a script may add to. It gets copies. What it writes over
/// any other file it never saw, so the person's stays.
pub const SEEDS: [&str; 12] = [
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
/// Files of a home folder that a shell or the session runs by itself.
const AT_LOGIN: [&str; 16] = [
    ".bash_login",
    ".bash_profile",
    ".bashrc",
    ".config/autostart",
    ".config/environment.d",
    ".config/fish",
    ".config/systemd",
    ".profile",
    ".xprofile",
    ".xsession",
    ".xsessionrc",
    ".zlogin",
    ".zprofile",
    ".zshenv",
    ".zshrc",
    "Library/LaunchAgents",
];

/// What came of a step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    pub is_ok: bool,
    pub text: String,
}

/// A file of the person as it is and as a script wants it.
struct Changed {
    id: String,
    old: String,
    new: String,
}

/// What a step that runs nothing comes to.
enum Offer {
    /// Something comes where nothing was, or is there already.
    Comes,
    /// A file of the person changes. The text in the middle names the change.
    Changes(PathBuf, String, String),
    /// Something is there, or would be, that cannot be shown whole. So it is not done.
    Stays(String),
}

/// What the steps of one version of an entry came to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Done {
    /// The hash of the steps and of what they take.
    steps: String,
    outcomes: Vec<Outcome>,
    /// Whether what they made was looked at to the end.
    is_gathered: bool,
    pub made: Made,
    /// Programs by their name.
    programs: BTreeMap<String, PathBuf>,
    left: Vec<Left>,
    /// They left more in their home folder than that.
    is_more: bool,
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

/// The change of one file by another, if that can be shown.
fn replaced(from: &Path, to: &Path) -> std::result::Result<Option<(String, String)>, String> {
    if to.symlink_metadata().is_err() {
        return Ok(None);
    }
    let old = text_there(to).map_err(|why| format!("What is there {why}"))?;
    let new = text_there(from).map_err(|why| format!("The entry's file {why}"))?;
    Ok(old.zip(new))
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
        if done.steps == look.steps {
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
        let is_applied = Journal::open(&folder).map_or(true, |journal| !journal.is_empty());
        for (at, step) in look.setup.steps.iter().enumerate() {
            if is_applied {
                break;
            }
            let Offer::Changes(path, id, difference) = self.offer(&folder, look, &step.work) else {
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
        if done.steps != look.steps {
            return Ok(out);
        }
        for left in done.left.iter().filter(|left| left.is_change) {
            if let Ok(Some(change)) = self.changed(&folder, &left.path) {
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

    /// What a script's change of its copy means for the file as it is now. Nothing if it
    /// has that already; why, if it cannot be shown.
    fn changed(&self, folder: &Path, path: &str) -> std::result::Result<Option<Changed>, String> {
        let text = |path: &Path| {
            let text = text_there(path).map_err(|why| format!("{} {why}", path.display()))?;
            text.ok_or_else(|| format!("{} is not there", path.display()))
        };
        let seen = text(&folder.join("seen").join(path))?;
        let made = text(&folder.join("home").join(path))?;
        let old = text(&self.places.home.join(path))?;
        let id = |more: &str| {
            let parts = ["left", path, &seen, &made, more];
            hash_of(&parts.map(str::as_bytes))
        };
        let (new, id) = match merged(&seen, &made, &old) {
            Ok(None) => return Ok(None),
            Ok(Some(new)) => (new, id("")),
            // All of it goes, so what goes is part of the approval.
            Err(new) => (new, id(&old)),
        };
        if difference(&old, &new).len() > MOST_SHOWN {
            return Err("the difference is too long to be shown".to_owned());
        }
        Ok(Some(Changed { id, old, new }))
    }

    /// What a step would do to what is there.
    fn offer(&self, folder: &Path, look: &Look, work: &Work) -> Offer {
        let (change, id, shown) = match work {
            Work::Run { .. } => return Offer::Comes,
            Work::Copy { from, to } => {
                let Some((from, path)) = self.source(look, from).zip(self.target(to)) else {
                    return Offer::Comes;
                };
                if from.is_dir() || is_same_file(&from, &path) {
                    return Offer::Comes;
                }
                let (old, new) = match replaced(&from, &path) {
                    Ok(Some(both)) => both,
                    Ok(None) => return Offer::Comes,
                    Err(why) => return Offer::Stays(why),
                };
                // All of it goes, so what goes is part of the approval.
                let name = path.as_os_str().as_encoded_bytes();
                let id = hash_of(&[b"copy", name, old.as_bytes(), new.as_bytes()]);
                (Some(path), id, difference(&old, &new))
            }
            Work::Setting(setting) => {
                let path = self.places.home.join(setting.agent.file());
                let value = self.filled(setting, &str::to_owned);
                let settled = match settled(folder, &path, setting.kind, &value) {
                    Ok(Some(settled)) => settled,
                    Ok(None) => return Offer::Comes,
                    Err(error) => return Offer::Stays(format!("The settings: {error}")),
                };
                let old = settled.old.as_deref();
                let mut shown = difference(old.unwrap_or_default(), &settled.new);
                // The entry's command stands in there, and not in the settings.
                if let Some(script) = settled.script() {
                    let name = settled.script_file(folder);
                    shown += &format!("\n {} is new:\n{}", name.display(), difference("", script));
                }
                let id = serde_json::to_string(setting).unwrap_or_default();
                let change = old.is_some().then_some(path);
                (change, hash_of(&[id.as_bytes()]), shown)
            }
        };
        match change {
            _ if shown.len() > MOST_SHOWN => {
                Offer::Stays("The difference is too long to be shown".to_owned())
            }
            Some(path) => Offer::Changes(path, id, shown),
            None => Offer::Comes,
        }
    }

    /// The steps for the person, with their state.
    pub fn shown(&self, key: &str, look: &Look, pending: &[Pending]) -> Vec<GalleryStep> {
        let done = self.done(key);
        let is_done = done.steps == look.steps && !look.setup.steps.is_empty();
        let folder = self.folder(key);
        let journal = Journal::open(&folder).ok();
        let applied = journal.as_ref().is_some_and(|journal| !journal.is_empty());
        let has_put = |path: &Path| {
            let mut journal = journal.iter().flat_map(Journal::puts);
            journal.any(|put| put == path)
        };
        let steps = look.setup.steps.iter().enumerate().map(|(at, step)| {
            let outcome = done.outcomes.get(at).filter(|_| is_done);
            let waits = pending.iter().find(|one| one.step == Some(at));
            let mut shown = GalleryStep {
                title: shorten(&step.title, 300),
                why: shorten(&step.why, 400),
                difference: visible(waits.map_or("", |one| &one.difference)),
                ..GalleryStep::default()
            };
            match &step.work {
                Work::Run { script, folder, .. } => {
                    shown.command = visible(script);
                    shown.folder = visible(&folder.shown());
                }
                Work::Copy { to, .. } => shown.file = visible(&to.shown()),
                Work::Setting(setting) => {
                    shown.file = format!("~/{}", setting.agent.file());
                    if waits.is_none() {
                        let value = self.filled(setting, &str::to_owned);
                        let text = serde_json::to_string_pretty(&value).unwrap_or_default();
                        shown.difference = visible(&difference("", &text));
                    }
                }
            }
            let (from, target) = match &step.work {
                Work::Copy { from, to } => (self.source(look, from), self.target(to)),
                _ => (None, None),
            };
            let is_in = target.as_ref().is_some_and(|path| has_put(path));
            let is_folder = from.is_some_and(|from| from.is_dir());
            if is_folder && !is_in && target.is_some_and(|path| path.is_dir()) {
                shown.why += " What is there by the same names stays as it is.";
            }
            if let Offer::Stays(why) = self.offer(&folder, look, &step.work)
                && !is_in
            {
                shown.difference = String::new();
                shown.state = GalleryStepState::Failed;
                shown.outcome = visible(&format!("{why}, so it stays as it is."));
                return shown;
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
            difference: visible(&one.difference),
            state: GalleryStepState::Asks,
            ..GalleryStep::default()
        }));
        steps
    }

    /// Runs the commands of an entry, once: those that worked never run again for the
    /// same version. None of them keeps the entry from opening.
    pub fn run(&self, key: &str, look: &Look, say: &dyn Fn(&str)) -> Result<()> {
        let folder = self.folder(key);
        let hash = &look.steps;
        let mut done = self.done(key);
        let is_same = done.steps == *hash;
        let is_whole = done.is_gathered && done.outcomes.iter().all(|outcome| outcome.is_ok);
        if !look.setup.has_commands() || is_same && is_whole {
            return Ok(());
        }
        if !is_same {
            done = Done {
                steps: hash.clone(),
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
        let found = Search::new(&folder, look, &self.places.home, &self.runner).find()?;
        (done.made, done.programs) = (found.made, found.programs);
        (done.left, done.is_more) = (found.left, found.is_more);
        done.is_gathered = true;
        Ok(write_json(&file, &done)?)
    }

    /// Whether nothing is left to be run for this version.
    pub fn is_finished(&self, key: &str, look: &Look) -> bool {
        let done = self.done(key);
        !look.setup.has_commands() || done.steps == look.steps && done.is_gathered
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
        let mut journal = Journal::open(&folder)?;
        let mut notes = Vec::new();
        let names = |name: &str| {
            let of = record.mods.get(name);
            of.map_or_else(|| name.to_owned(), |of| of.to.clone())
        };
        for (at, step) in look.setup.steps.iter().enumerate() {
            let waits = pending.iter().find(|one| one.step == Some(at));
            if waits.is_some_and(|one| !allowed.contains(&one.id)) {
                continue;
            }
            if let Offer::Stays(why) = self.offer(&folder, look, &step.work) {
                let file = match &step.work {
                    Work::Copy { to, .. } => to.shown(),
                    _ => step.title.clone(),
                };
                notes.push(format!("{file}: {why}, so it stays as it is."));
                continue;
            }
            let put = match &step.work {
                Work::Run { .. } => continue,
                Work::Copy { from, to } => {
                    let from = self.source(look, from);
                    let Some((from, path)) = from.zip(self.target(to)) else {
                        continue;
                    };
                    self.copy(&mut journal, &from, to, &path, &mut notes)
                }
                Work::Setting(setting) => {
                    let path = self.places.home.join(setting.agent.file());
                    let value = self.filled(setting, &names);
                    journal.settle(&path, setting.kind, &value).map(drop)
                }
            };
            if let Err(error) = put {
                notes.push(format!("{}: {error}", step.title));
            }
        }
        let done = self.done(key);
        if done.steps == look.steps {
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

    fn copy(
        &self,
        journal: &mut Journal,
        from: &Path,
        place: &Place,
        to: &Path,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        if !from.is_dir() {
            if to.symlink_metadata().is_err() {
                return journal.put(to, from, None, None).map(drop);
            }
            // As it was offered: another text there by now is refused.
            return match replaced(from, to) {
                Ok(Some((old, _))) => journal.put(to, from, Some(&old), None).map(drop),
                _ => Ok(()),
            };
        }
        // A folder is kept in the entry's own one.
        let below = match place {
            Place::Home(path) | Place::App(path) => path.trim_end_matches('/'),
            _ => return Ok(()),
        };
        let own = journal.folder().join("files").join(below);
        remove(&own)?;
        copy_all(from, &own)?;
        self.spread(journal, &own, to, below, notes)
    }

    /// Links a folder of the entry, or what is in it where others put things too.
    fn spread(
        &self,
        journal: &mut Journal,
        own: &Path,
        to: &Path,
        below: &str,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        let is_new = to.symlink_metadata().is_err();
        let is_open = match is_new {
            true => is_shared(below),
            false => to.is_dir() && !leads_to_entry(to, &self.places.setups()),
        };
        if !is_open || own.is_symlink() || !own.is_dir() {
            return link(journal, to, own, notes);
        }
        let mut names: Vec<_> = fs::read_dir(own)?
            .flatten()
            .map(|one| one.file_name())
            .collect();
        names.sort();
        for name in names {
            let below = format!("{below}/{}", name.to_string_lossy());
            self.spread(journal, &own.join(&name), &to.join(&name), &below, notes)?;
        }
        Ok(())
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
            link(
                journal,
                &self.places.programs().join(name),
                path,
                &mut notes,
            )?;
            if names_local {
                let to = self.places.home.join(".local/bin").join(name);
                link(journal, &to, path, &mut notes)?;
            }
        }
        for left in &done.left {
            let (from, to) = (
                folder.join("home").join(&left.path),
                self.places.home.join(&left.path),
            );
            if !left.is_change {
                // The person and the agent write to these, so no link leads away.
                let text = text_there(&from).ok().flatten();
                match text.filter(|_| SEEDS.contains(&left.path.as_str())) {
                    Some(text) if to.symlink_metadata().is_err() => {
                        journal.put(&to, &from, None, Some(["", &text]))?;
                    }
                    _ => link(journal, &to, &from, &mut notes)?,
                }
                continue;
            }
            let change = match self.changed(folder, &left.path) {
                Ok(change) => change,
                Err(why) => {
                    let to = to.display();
                    notes.push(format!(
                        "{to} stays as it is, whatever a script made of it: {why}."
                    ));
                    continue;
                }
            };
            let text = |of: &str| text_there(&folder.join(of).join(&left.path));
            let (seen, made, now) = (text("seen")?, text("home")?, text_there(&to)?);
            let (old, new) = match change {
                Some(change) if allowed.contains(&change.id) => (change.old, change.new),
                Some(_) => continue,
                // It has that already, maybe from another entry, which can go.
                None => (now.clone().unwrap_or_default(), now.unwrap_or_default()),
            };
            let file = folder.join("new").join(&left.path);
            yebisu_gallery::write(&file, new.as_bytes())?;
            let script = [seen.unwrap_or_default(), made.unwrap_or_default()];
            let script = script.each_ref().map(String::as_str);
            journal.put(&to, &file, Some(&old), Some(script))?;
        }
        if done.is_more {
            let home = folder.join("home");
            notes.push(format!(
                "A script made more for the home folder than is put there. The rest is in {}.",
                home.display()
            ));
        }
        Ok(notes)
    }

    /// What the entry has in the person's home folder now, and what of that runs by
    /// itself. A script can put anything there, so all of it is named.
    pub fn told(&self, key: &str) -> Vec<String> {
        /// Characters of names in one sentence.
        const LENGTH: usize = 280;
        let Ok(journal) = Journal::open(&self.folder(key)) else {
            return Vec::new();
        };
        let puts: BTreeSet<String> = journal
            .in_place()
            .filter(|path| {
                !path.starts_with(&self.places.app) && !path.starts_with(&self.places.state)
            })
            .filter_map(|path| path.strip_prefix(&self.places.home).ok())
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let runs = |path: &&String| {
            let mut all = AT_LOGIN.iter();
            all.any(|one| {
                path.strip_prefix(one)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
        };
        let at_login = puts.iter().filter(runs).map(|path| {
            format!(
                "It put {} into your home folder, which runs by itself when you log in or open a shell.",
                visible(&format!("~/{path}"))
            )
        });
        let mut out: Vec<String> = at_login.collect();
        let mut names = String::new();
        for path in puts.iter().filter(|path| !runs(path)) {
            let path = visible(&format!("~/{path}"));
            if !names.is_empty() && names.len() + path.len() > LENGTH {
                out.push(format!("In your home folder it made or changed {names}."));
                names.clear();
            }
            if !names.is_empty() {
                names += ", ";
            }
            names += &path;
        }
        if !names.is_empty() {
            out.push(format!("In your home folder it made or changed {names}."));
        }
        out
    }

    /// Takes everything out of the person's folders again.
    pub fn undo(&self, key: &str) -> Result<Vec<String>> {
        let folder = self.folder(key);
        if !folder.exists() {
            return Ok(Vec::new());
        }
        take_back(&folder)
    }

    /// Undoes what entries left whose mods are not in the app. Returns what could not be.
    pub fn undo_others(
        &self,
        loaded: &dyn Fn(&str) -> bool,
        keys: &[String],
    ) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        let loaded: BTreeSet<PathBuf> = keys
            .iter()
            .filter(|key| loaded(key))
            .map(|key| self.folder(key))
            .collect();
        for entry in fs::read_dir(self.places.setups()).into_iter().flatten() {
            let folder = entry?.path();
            if !loaded.contains(&folder) {
                notes.append(&mut take_back(&folder)?);
            }
        }
        Ok(notes)
    }

    /// Forgets an entry and its folder, but for copies of the person's files that its
    /// notes speak of.
    pub fn forget(&self, key: &str, notes: &mut Vec<String>) {
        let folder = self.folder(key);
        let gone = match notes.is_empty() {
            true => remove(&folder).map_err(Into::into),
            false => self.clear(&folder),
        };
        if let Err(error) = gone {
            let folder = folder.display();
            notes.push(format!("{folder} could not be deleted: {error}"));
        }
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

/// Takes back what an entry put somewhere. A journal that cannot be read is put aside, so
/// that it keeps nothing from being stopped, removed or started.
fn take_back(folder: &Path) -> Result<Vec<String>> {
    match Journal::open(folder) {
        Ok(mut journal) => journal.undo(),
        Err(error) => {
            let aside = Journal::put_aside(folder)?;
            Ok(vec![format!(
                "What it put into your home folder could not be taken back: {error}. The list \
                 of it is {}.",
                aside.display()
            )])
        }
    }
}

/// A link where nothing is; otherwise both are named.
fn link(journal: &mut Journal, at: &Path, to: &Path, notes: &mut Vec<String>) -> Result<()> {
    if !journal.link(at, to)? && !fs::read_link(at).is_ok_and(|now| now == to) {
        notes.push(format!(
            "{} was there already and stays as it is. The entry's is {}.",
            at.display(),
            to.display()
        ));
    }
    Ok(())
}
