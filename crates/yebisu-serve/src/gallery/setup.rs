//! What an entry needs beside its files: its steps are run once after the approval,
//! what they make goes to its mods and into the home folder, and goes again with the
//! entry.
//!
//! Each entry has a folder in `setups`, with `journal.json`, which says what was put into
//! the person's own folders, and what [`kept`] keeps for the person. In it each version
//! has a folder of its own: `work` with a copy of its repository, `home`, which its steps
//! take for the home folder, and `log.txt`. So an update can be made ready, and fail,
//! while nothing of the version that runs changes. The other one goes once it is over.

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
    install::Made,
    place::slug,
    read_json, remove,
    setup::{Place, Setting, Step, Work, settings},
    shorten,
    state::Installed,
    tools::Programs,
    visible, write_json,
};

use super::{
    card::Placed,
    entry::Look,
    journal::{self, Journal},
    kept::{self, Stayed},
    made::{APP, Left, Search},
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
pub(super) const AT_LOGIN: [&str; 17] = [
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
    pub(super) outcomes: Vec<Outcome>,
    /// Whether what they made was looked at to the end.
    is_gathered: bool,
    pub made: Made,
    /// Programs by their name.
    pub(super) programs: BTreeMap<String, PathBuf>,
    pub(super) left: Vec<Left>,
    /// They left more in their home folder than that.
    pub(super) is_more: bool,
}

impl Done {
    pub fn has_run(&self) -> bool {
        !self.outcomes.is_empty()
    }
}

/// A file or folder of an entry, and the repository that it is in.
pub(super) struct Source<'a> {
    pub path: PathBuf,
    pub root: &'a Path,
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

    /// Everything of one version, in the folder of its entry.
    pub(super) fn built(&self, key: &str, look: &Look) -> PathBuf {
        self.folder(key).join(version(&look.hash))
    }

    pub(super) fn done(&self, key: &str, look: &Look) -> Done {
        read_json(&self.built(key, look).join("done.json")).unwrap_or_default()
    }

    /// What the steps of this very version made. Nothing if they did not run.
    pub fn made(&self, key: &str, look: &Look) -> Made {
        self.done(key, look).made
    }

    /// Where a file of a step is now.
    pub(super) fn source<'a>(&self, look: &'a Look, place: &Place) -> Option<Source<'a>> {
        match place {
            Place::Repository(path) => Some(Source {
                path: look.root.join(path),
                root: &look.root,
            }),
            Place::Mod(name, path) => {
                let of = look.plan.mods.get(name)?;
                Some(Source {
                    path: of.folder.join(path),
                    root: &of.root,
                })
            }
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

    /// The setting with the folders of this host, those of its mods by the names that they
    /// get here.
    pub(super) fn filled(&self, setting: &Setting, look: &Look) -> Value {
        let app = self.places.app.to_string_lossy();
        let home = self.places.home.to_string_lossy();
        let of_mod = |name: &str| {
            let folder = self.places.app.join("mods").join(look.name_here(name));
            folder.to_string_lossy().into_owned()
        };
        settings::filled(&setting.value, &home, &app, &of_mod)
    }

    /// Runs the commands of an entry, once: those that worked never run again for the
    /// same version. None of them keeps the entry from opening.
    pub fn run(&self, key: &str, look: &Look, say: &dyn Fn(&str)) -> Result<()> {
        let built = self.built(key, look);
        let mut done = self.done(key, look);
        let is_whole = done.is_gathered && done.outcomes.iter().all(|outcome| outcome.is_ok);
        if !look.setup.has_commands() || is_whole {
            return Ok(());
        }
        if !done.has_run() {
            remove(&built)?;
            fs::create_dir_all(&built)?;
            self.fill(&self.folder(key), &built, look)?;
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
            outcomes.push(self.step(&built, look, step, say)?);
        }
        if self.runner.is_ended() {
            return Ok(());
        }
        // What failed is told, whatever becomes of the rest.
        (done.outcomes, done.is_gathered) = (outcomes, false);
        let file = built.join("done.json");
        write_json(&file, &done)?;
        say("Looking at what the steps made");
        let entry = self.folder(key);
        let search = Search::new(&built, &entry, look, &self.places, &self.runner);
        let found = search.find()?;
        (done.made, done.programs) = (found.made, found.programs);
        (done.left, done.is_more) = (found.left, found.is_more);
        done.is_gathered = true;
        Ok(write_json(&file, &done)?)
    }

    /// Whether nothing is left to be run for this version.
    pub fn is_finished(&self, key: &str, look: &Look) -> bool {
        !look.setup.has_commands() || self.done(key, look).is_gathered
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
    fn fill(&self, entry: &Path, folder: &Path, look: &Look) -> Result<()> {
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
        let person = Without::new(entry);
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
        let mut told = self.kept(key);
        told.extend(words::told(
            &at_login.into_iter().map(name).collect::<Vec<_>>(),
            &others.into_iter().map(name).collect::<Vec<_>>(),
            &journal.file(),
        ));
        told
    }

    /// Where there is something of the person's from before the entry came. The answer that
    /// said so first can have been lost with the link.
    pub fn kept(&self, key: &str) -> Vec<String> {
        let folder = self.folder(key);
        let copies = kept::copies(&folder).map(|copies| {
            format!(
                "Files of yours from before it came that could not be put back are in {}. This \
                 host never deletes them.",
                copies.display()
            )
        });
        let journal = Journal::open(&folder).ok();
        let script = journal.and_then(|journal| journal.left_script());
        let script = script.map(|script| {
            format!(
                "{} runs the status line that you had before it came. This host never deletes it.",
                script.display()
            )
        });
        copies.into_iter().chain(script).collect()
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

    /// Whether what it put into the person's folders still leads somewhere.
    pub fn is_whole(&self, key: &str) -> bool {
        let folder = self.folder(key);
        let content = Placed::read(&folder).content;
        content.is_empty() || folder.join(version(&content)).is_dir()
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

    /// Deletes every version of an entry but the one that is installed.
    pub fn tidy(&self, key: &str, installed: Option<&Installed>) -> Result<()> {
        let hash = installed.map_or("", |one| &one.hash);
        tidy(&self.folder(key), hash)
    }

    /// The same for all entries, those that are not installed too.
    pub fn tidy_all(&self, installed: &BTreeMap<String, Installed>) -> Result<()> {
        let all = installed.iter();
        let all = all.map(|(key, one)| (self.folder(key), one.hash.as_str()));
        let all: BTreeMap<PathBuf, &str> = all.collect();
        for entry in fs::read_dir(self.places.setups()).into_iter().flatten() {
            let folder = entry?.path();
            tidy(&folder, all.get(&folder).copied().unwrap_or_default())?;
        }
        Ok(())
    }

    /// Whether Python programs of mods need to hear of the entry's packages.
    pub fn has_python(&self, key: &str, look: &Look) -> bool {
        self.built(key, look).join(PYTHON).is_dir()
    }
}

/// Packages that steps installed for Python, in the folder of a version.
const PYTHON: &str = "home/python";

/// What the folder of a version is called.
fn version(hash: &str) -> String {
    hash.chars().take(16).collect()
}

fn tidy(folder: &Path, hash: &str) -> Result<()> {
    let version = version(hash);
    let mut stays: Vec<&str> = journal::OWN.to_vec();
    stays.push(super::card::PLACED);
    stays.push(&version);
    kept::clear(folder, &stays)
}

/// The folders with Python packages of all entries that are in, for the window.
pub fn python_folders(places: &Places) -> Vec<PathBuf> {
    let all = fs::read_dir(places.setups())
        .into_iter()
        .flatten()
        .flatten();
    let all = all.map(|entry| entry.path()).filter_map(|folder| {
        let content = Placed::read(&folder).content;
        let python = folder.join(version(&content)).join(PYTHON);
        (!content.is_empty() && python.is_dir()).then_some(python)
    });
    let mut all: Vec<PathBuf> = all.collect();
    all.sort();
    all
}

/// What was taken back.
#[derive(Default)]
pub(super) struct Back {
    stayed: Vec<Stayed>,
    /// What went wrong as a whole.
    trouble: Option<String>,
}

impl Back {
    /// For the person. `is_new` says which files were written again since.
    pub fn told(&self, is_new: &dyn Fn(&Path) -> bool) -> Vec<String> {
        let stayed = self.stayed.iter();
        let stayed = stayed.filter_map(|one| one.told(is_new(&one.path)));
        self.trouble.clone().into_iter().chain(stayed).collect()
    }
}

/// Takes back what an entry put somewhere. A journal that cannot be read is put aside, so
/// that it keeps nothing from being stopped, removed or started.
pub(super) fn take_back(folder: &Path) -> Result<Back> {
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
