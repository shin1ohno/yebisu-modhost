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

use super::{
    card::{Offer, Placed, own_copy, replaced},
    entry::Look,
    journal::{Journal, text_there},
    kept::{self, Stayed},
    made::{APP, Left, Search, is_shared, leads_to_entry, names_local_bin},
    runner::{Job, Runner},
    without::Without,
    words,
};
use crate::{Result, places::Places};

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
/// Folders whose being there tells a script that the person has the agent, or a Herdr.
const AGENTS: [&str; 10] = [
    ".agents",
    ".claude",
    ".codex",
    ".config",
    ".config/herdr",
    ".config/herdr-core",
    ".config/opencode",
    ".gemini",
    ".local",
    ".pi",
];
/// Files of a home folder that a shell or the session runs by itself.
const AT_LOGIN: [&str; 17] = [
    ".bash_aliases",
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

/// What the steps of one version of an entry came to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Done {
    /// The hash of the steps and of what they take.
    pub(super) steps: String,
    pub(super) outcomes: Vec<Outcome>,
    /// Whether what they made was looked at to the end.
    is_gathered: bool,
    pub made: Made,
    /// Programs by their name.
    programs: BTreeMap<String, PathBuf>,
    pub(super) left: Vec<Left>,
    /// They left more in their home folder than that.
    is_more: bool,
}

pub struct Setups {
    pub(super) places: Places,
    /// Where the person's programs are.
    here: Programs,
    pub runner: Runner,
}

pub(super) fn hash_of(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let hash = hash.finalize();
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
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

    pub(super) fn done(&self, key: &str) -> Done {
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
    pub(super) fn source(&self, look: &Look, place: &Place) -> Option<PathBuf> {
        match place {
            Place::Repository(path) => Some(look.root.join(path)),
            Place::Mod(name, path) => Some(look.plan.mods.get(name)?.folder.join(path)),
            _ => None,
        }
    }

    pub(super) fn target(&self, place: &Place) -> Option<PathBuf> {
        match place {
            Place::Home(path) => Some(self.places.home.join(path)),
            Place::App(path) => Some(self.places.app.join(path)),
            _ => None,
        }
    }

    /// The setting with the folders of this host; `names` has the mods' names in the app.
    pub(super) fn filled(&self, setting: &Setting, names: &dyn Fn(&str) -> String) -> Value {
        let app = self.places.app.to_string_lossy();
        let home = self.places.home.to_string_lossy();
        let of_mod = |name: &str| {
            let folder = self.places.app.join("mods").join(names(name));
            folder.to_string_lossy().into_owned()
        };
        settings::filled(&setting.value, &home, &app, &of_mod)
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
        // An update runs them before the old version is taken back. What that put into
        // these files is not the person's.
        let person = Without::new(folder);
        for name in SEEDS {
            if let Some(bytes) = person.bytes(&self.places.home.join(name)).ok().flatten() {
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
        let person = Without::new(&folder);
        let mut placed = Placed {
            content: look.hash.clone(),
            ..Placed::default()
        };
        let mut journal = Journal::open(&folder)?;
        let mut notes = Vec::new();
        let names = |name: &str| {
            let of = record.mods.get(name);
            of.map_or_else(|| name.to_owned(), |of| of.to.clone())
        };
        for (at, step) in look.setup.steps.iter().enumerate() {
            let waits = pending.iter().find(|one| one.step == Some(at));
            if let Some(one) = waits.filter(|one| !allowed.contains(&one.id)) {
                // The card showed all of them, so this one is new since.
                notes.push(format!(
                    "{} changed after you allowed what the entry does to it, so it stays as it is. \
                     Installing the entry again asks for it.",
                    one.path.display()
                ));
                continue;
            }
            if let Offer::Stays(why) = self.offer(&person, &folder, look, &step.work) {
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
            match put {
                Ok(()) => drop(placed.steps.insert(at)),
                Err(error) => notes.push(format!("{}: {error}", step.title)),
            }
        }
        let done = self.done(key);
        if done.steps == look.steps {
            let scripts = pending.iter().filter(|one| one.step.is_none());
            let scripts = scripts.filter(|one| allowed.contains(&one.id));
            let allowed = scripts.map(|one| one.path.as_path()).collect();
            notes.extend(self.put_made(&mut journal, &folder, look, &done, &allowed)?);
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
        placed.write(&folder)?;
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
            return match replaced(&Without::nothing(), from, to) {
                Ok(Some((old, _))) => journal.put(to, from, Some(&old), None).map(drop),
                _ => Ok(()),
            };
        }
        // A folder is kept in the entry's own one.
        let (Place::Home(below) | Place::App(below)) = place else {
            return Ok(());
        };
        let below = below.trim_end_matches('/');
        let Some(own) = own_copy(journal, place) else {
            return Ok(());
        };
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
        allowed: &BTreeSet<&Path>,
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
            let change = match self.changed(&Without::nothing(), folder, &left.path) {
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
                Some(change) if allowed.contains(to.as_path()) => (change.old, change.new),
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
    /// itself. A script can put anything there, so all of it is named, or counted with
    /// the place of the whole list.
    pub fn told(&self, key: &str) -> Vec<String> {
        let folder = self.folder(key);
        let Ok(journal) = Journal::open(&folder) else {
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
        let name = |path: &String| visible(&format!("~/{path}"));
        let (at_login, others): (Vec<&String>, Vec<&String>) = puts.iter().partition(runs);
        let mut told = kept_for(&folder, &journal);
        told.extend(words::told(
            &at_login.into_iter().map(name).collect::<Vec<_>>(),
            &others.into_iter().map(name).collect::<Vec<_>>(),
            &journal.file(),
        ));
        told
    }

    /// Takes everything out of the person's folders again.
    pub fn undo(&self, key: &str) -> Result<Vec<String>> {
        let folder = self.folder(key);
        if !folder.exists() {
            return Ok(Vec::new());
        }
        let back = take_back(&folder)?;
        Ok(back.told(&|_| false))
    }

    /// Puts what this version brings into the person's folders, in the place of what the
    /// entry has there. Returns what the person should know, when all of that is over.
    pub fn exchange(
        &self,
        key: &str,
        look: &Look,
        record: &Record,
        allowed: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        let folder = self.folder(key);
        let back = match folder.exists() {
            true => take_back(&folder)?,
            false => Back::default(),
        };
        let notes = self.apply(key, look, record, allowed)?;
        let journal = Journal::open(&folder)?;
        let mut all = back.told(&|path| journal.puts().any(|put| put == path));
        all.extend(notes);
        Ok(all)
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
                notes.append(&mut take_back(&folder)?.told(&|_| false));
            }
        }
        Ok(notes)
    }

    /// Forgets an entry and its folder, but for what is kept there for the person.
    pub fn forget(&self, key: &str, notes: &mut Vec<String>) {
        let folder = self.folder(key);
        if let Err(error) = kept::clear(&folder, &[]) {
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

/// What was taken back.
#[derive(Default)]
struct Back {
    stayed: Vec<Stayed>,
    /// What went wrong as a whole.
    trouble: Option<String>,
}

impl Back {
    /// For the person. `is_new` says which files were written again since.
    fn told(&self, is_new: &dyn Fn(&Path) -> bool) -> Vec<String> {
        let stayed = self.stayed.iter();
        let stayed = stayed.filter_map(|one| one.told(is_new(&one.path)));
        self.trouble.clone().into_iter().chain(stayed).collect()
    }
}

/// Takes back what an entry put somewhere. A journal that cannot be read is put aside, so
/// that it keeps nothing from being stopped, removed or started.
fn take_back(folder: &Path) -> Result<Back> {
    Placed::forget(folder)?;
    Ok(match Journal::open(folder) {
        Ok(mut journal) => Back {
            stayed: journal.take_back()?,
            trouble: None,
        },
        Err(error) => {
            let aside = Journal::put_aside(folder)?;
            Back {
                stayed: Vec::new(),
                trouble: Some(format!(
                    "What it put into your home folder could not be taken back: {error}. The \
                     list of it is in {}, with copies of the files that were there before.",
                    aside.display()
                )),
            }
        }
    })
}

/// Where there is something of the person's from before the entry came. The answer that
/// said so first can have been lost with the link.
fn kept_for(folder: &Path, journal: &Journal) -> Vec<String> {
    let copies = kept::copies(folder).map(|copies| {
        format!(
            "Files of yours from before it came that could not be put back are in {}. This host \
             never deletes them.",
            copies.display()
        )
    });
    let script = journal.left_script().map(|script| {
        format!(
            "{} runs the status line that you had before it came. This host never deletes it.",
            script.display()
        )
    });
    copies.into_iter().chain(script).collect()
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
