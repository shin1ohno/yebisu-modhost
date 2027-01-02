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
    os::unix::fs::symlink,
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
    setup::{
        Place, Setting, Step, Work,
        settings::{
            self,
            app_home::{USUAL, called, led_file, led_value},
        },
    },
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
    made::{APP, Left, Search, is_shared},
    results::{Results, talks},
    runner::{Job, Runner},
    started,
    without::Without,
    words,
    written::Written,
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
    /// Programs that are for terminals and agents too.
    pub(super) apart: BTreeSet<String>,
    /// What they wrote into Herdr's folder and is not taken over, with the reason.
    pub(super) not_taken: Vec<String>,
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

    /// A file of a step as it is written at a place.
    pub(super) fn written(&self, built: &Path, from: &Path, to: &Place) -> Written {
        if let Some(program) = program_apart(built, from, to) {
            let starter = started::starter(&self.places, &program);
            return Written::new(from.to_owned(), Some(starter)).program(true);
        }
        Written::new(from.to_owned(), self.led(from, to)).program(is_among_programs(to))
    }

    /// The text of the entry's file with the places that it has here, if it names some.
    pub(super) fn led(&self, from: &Path, to: &Place) -> Option<String> {
        let led = led_file(from, from.file_name().unwrap_or_default().as_ref());
        if matches!(to, Place::App(_)) {
            return led;
        }
        // A terminal finds another program of Herdr's name, or none.
        let herdr = self.places.herdr_for_ipad();
        let text = led.clone().or_else(|| fs::read_to_string(from).ok())?;
        called(&text, &herdr.to_string_lossy()).or(led)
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
        let value = settings::filled(&setting.value, &home, &app, &of_mod);
        self.started(&setting.value, &led_value(&value))
    }

    /// A setting with its commands started for the iPad's window, as far as they are about
    /// something of the entry or of Herdr's. `told` is what the documents say.
    fn started(&self, told: &Value, value: &Value) -> Value {
        const OWN: [&str; 4] = ["@mod:", "@app@", "@home@", "herdr"];
        match (told, value) {
            (Value::Object(told), Value::Object(all)) => {
                let nothing = Value::Null;
                let all = all.iter().map(|(key, value)| {
                    let told = told.get(key).unwrap_or(&nothing);
                    let value = match (key.as_str(), told, value) {
                        ("command", Value::String(told), Value::String(command))
                            if OWN.iter().any(|own| told.contains(own)) =>
                        {
                            started::in_front(&self.places, command).into()
                        }
                        _ => self.started(told, value),
                    };
                    (key.clone(), value)
                });
                all.collect()
            }
            (Value::Array(told), Value::Array(all)) => {
                let all = told.iter().zip(all);
                all.map(|(told, value)| self.started(told, value)).collect()
            }
            _ => value.clone(),
        }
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
        let results = Results::new(&self.places, &self.runner, &built, look, &found);
        done.apart = results.lead(&found)?;
        (done.made, done.programs) = (found.made, found.programs);
        done.not_taken = found.not_taken;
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
        // Who names the usual folder means this one.
        let usual = home.join(USUAL);
        let below = APP.strip_prefix(".config/").unwrap_or(APP);
        symlink(below, &usual)?;
        for name in AGENTS {
            if self.places.home.join(name).is_dir() {
                fs::create_dir_all(home.join(name))?;
            }
        }
        // An update runs them before the old version is taken back. What that put into
        // these files is not the person's.
        let person = Without::new(entry);
        let seeds = SEEDS.map(str::to_owned).into_iter();
        for name in seeds.chain(self.seeds_in_app()) {
            if let Some(bytes) = person.bytes(&self.places.real(&name)).ok().flatten() {
                yebisu_gallery::write(&home.join(&name), &bytes)?;
                yebisu_gallery::write(&folder.join("seen").join(&name), &bytes)?;
            }
        }
        Ok(())
    }

    /// The same in Herdr's folder: its settings, and what it shows and how.
    fn seeds_in_app(&self) -> Vec<String> {
        let mut out = Vec::new();
        for folder in ["", "layouts/", "themes/"] {
            let all = fs::read_dir(self.places.app.join(folder))
                .into_iter()
                .flatten()
                .flatten();
            let names = all.filter_map(|one| one.file_name().into_string().ok());
            let is_seed = |name: &String| {
                !name.starts_with('.') && (name.ends_with(".json") || name.ends_with(".local.md"))
            };
            out.extend(
                names
                    .filter(is_seed)
                    .map(|name| format!("{APP}/{folder}{name}")),
            );
        }
        out.sort();
        out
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

    /// What the entry has in the person's home folder and in Herdr's now, and what of that
    /// runs by itself. A script can put anything there, so all of it is named, or counted
    /// with the place of the whole list.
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
        // A folder that is the entry's alone is named once.
        let whole = |top: &Path, is_shared: &dyn Fn(&str) -> bool| -> Vec<String> {
            let folders = journal.folders();
            let folders = folders.filter_map(|path| path.strip_prefix(top).ok());
            let folders = folders.filter_map(Path::to_str);
            folders
                .filter(|path| !is_shared(path))
                .map(str::to_owned)
                .collect()
        };
        let others = words::grouped(&others, &whole(&self.places.home, &is_shared));
        let mut told = self.kept(key);
        told.extend(words::told(
            &at_login.into_iter().map(name).collect::<Vec<_>>(),
            &others.iter().map(name).collect::<Vec<_>>(),
            &journal.file(),
        ));
        let app = journal.in_place();
        let app = app.filter_map(|path| path.strip_prefix(&self.places.app).ok());
        let app: BTreeSet<String> = app.map(|path| visible(&path.to_string_lossy())).collect();
        let is_top = |path: &str| path == "data" || path == "mods";
        let folders = whole(&self.places.app, &is_top);
        told.extend(words::told_in_app(&words::grouped(
            &app.iter().collect::<Vec<_>>(),
            &folders,
        )));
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

    /// Whether a script changed what mods share, which Herdr keeps in memory.
    pub fn has_shared(&self, key: &str, look: &Look) -> bool {
        let path = format!("{APP}/shared.json");
        self.done(key, look)
            .left
            .iter()
            .any(|left| left.path == path)
    }

    /// Whether Python programs of mods need to hear of the entry's packages.
    pub fn has_python(&self, key: &str, look: &Look) -> bool {
        self.built(key, look).join(PYTHON).is_dir()
    }
}

/// Where the file of a step is kept, if it is a program for terminals that has to find the
/// iPad's window: a small one of ours takes its place and starts it. `built` is the folder
/// of the version.
pub(super) fn program_apart(built: &Path, from: &Path, to: &Place) -> Option<PathBuf> {
    let Place::Home(below) = to else {
        return None;
    };
    let is_program = is_among_programs(to) && from.is_file() && talks(from, &[]);
    is_program.then(|| built.join("files").join(below))
}

/// Whether a file is put where a shell finds programs.
fn is_among_programs(to: &Place) -> bool {
    let Place::Home(below) = to else {
        return false;
    };
    let folder = below.rsplit_once('/').map(|(folder, _)| folder);
    folder.is_some_and(|folder| [".local/bin", "bin"].contains(&folder))
}

/// Packages that steps installed for Python, in the folder of a version.
const PYTHON: &str = "home/python";

/// What the folder of a version is called.
pub(super) fn version(hash: &str) -> String {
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
