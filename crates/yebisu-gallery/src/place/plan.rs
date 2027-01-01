//! The plan of an installation: what goes where. Making it runs nothing of the
//! entry and writes nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::{
    borrow::{Files, Source},
    code::Prints,
    draft::Draft,
    files::{Reader, names},
    json::{self, Dict},
    layout::Part,
    needs::{Index, Shelf},
    set::package,
    snippets::{Exports, MODULES},
    text::{self, patterns},
};
use crate::{Error, Result, tree::Tree};

/// What Herdr ships with.
#[derive(Clone, Debug)]
pub struct Shipped {
    /// Herdr's own window, layouts/main.json.
    pub main: Value,
    pub mods: BTreeSet<String>,
    /// Their folder.
    pub folder: PathBuf,
    pub themes: BTreeSet<String>,
    pub prints: Prints,
    /// What its modules offer to a mod.
    pub exports: Exports,
    /// The keys.json the app writes at its first start.
    pub keys: String,
    /// Of the Herdr these files came with, if that is known.
    pub version: Option<String>,
}

patterns! {
    DECLARED = r"(?m)^\s*(?:export )?(?:declare )?(?:function|const|class|let)\s+(\w+)";
    EXPORTED = r"export \{([^}]*)\}";
}

/// What a type file says its module offers.
fn exported(types: &str) -> BTreeSet<String> {
    let all = DECLARED.all(types).into_iter();
    let mut names: BTreeSet<String> = all.map(|one| one.text(1).to_owned()).collect();
    for list in EXPORTED.all(types) {
        let all = list.text(1).split(',').map(str::trim);
        let all = all.filter(|name| !name.is_empty());
        names.extend(all.map(|name| name.rsplit(" as ").next().unwrap_or(name).trim().to_owned()));
    }
    names
}

impl Shipped {
    /// Reads herdr-app's folder `defaults`.
    pub fn read(defaults: &Path) -> Result<Self> {
        let main = defaults.join("layouts/main.json");
        let mods = defaults.join("mods");
        let keys = if cfg!(target_os = "macos") {
            "keys.macos.json"
        } else {
            "keys.json"
        };
        let main = json::load(&main).ok_or(Error::Defaults(main))?;
        let own = names(&defaults.join("themes")).into_iter();
        let own = own.filter_map(|file| Some(file.strip_suffix(".json")?.to_owned()));
        let themes = ["graphite", "ink", "moss", "paper"].map(str::to_owned);
        let types = |module: &str| {
            let file = format!("{module}.d.ts");
            let places = [defaults.join(&file), mods.join("tabs").join(&file)];
            let text = places.iter().find_map(|place| text::read(place));
            (module.to_owned(), exported(&text.unwrap_or_default()))
        };
        let version = text::read(&defaults.join("VERSION"));
        Ok(Self {
            main,
            mods: names(&mods).into_iter().collect(),
            themes: themes.into_iter().chain(own).collect(),
            prints: Prints::read(&mods),
            exports: MODULES.into_iter().map(types).collect(),
            version: version.map(|text| text.trim().to_owned()),
            keys: text::read(&defaults.join(keys)).unwrap_or_else(|| "{}\n".to_owned()),
            folder: mods,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mod,
    Layout,
}

/// An entry with its files on this computer.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    /// `owner__repository`, in small letters.
    pub repository: &'a str,
    /// The repository's files.
    pub root: &'a Path,
    /// The entry's folder in it; empty for all of it.
    pub path: &'a str,
    pub kind: Kind,
    pub layout_files: &'a [String],
}

/// A mod folder to install.
#[derive(Clone, Debug)]
pub struct ModFolder {
    pub folder: PathBuf,
    /// Its mod.json.
    pub about: Dict,
    pub has_view: bool,
    /// What an installation copies.
    pub files: Tree,
    /// Files that are not in its folder or are other ones there, by their path in it.
    pub extra: Files,
    /// Of all these files: two entries that bring the same ones share a folder.
    pub hash: String,
    /// Why it is needed, if it is not the entry's own.
    pub needed: Option<String>,
    /// The other repository it comes from.
    pub repository: Option<String>,
    /// And the commit of that.
    pub commit: Option<String>,
    /// The repository's files, which its links may not leave.
    pub root: PathBuf,
    /// Taken for its files: what it opens is no part of this entry.
    pub is_files_only: bool,
    /// The mod of Herdr's it is a changed copy of.
    pub copy_of: Option<String>,
    /// Files it imports that are nowhere: a build may make them.
    pub lacks: Vec<String>,
    /// Others import from it by its name, so it cannot have another one.
    pub is_fixed: bool,
}

/// A mod that comes from another repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Foreign {
    pub name: String,
    /// `owner/repository`.
    pub repository: String,
    pub path: String,
    pub why: String,
    /// The commit, branch or tag that the entry names, if the gallery does not know
    /// the repository.
    pub reference: Option<String>,
    /// The gallery does not know it: the entry's own files name it.
    pub is_companion: bool,
}

/// A name that several authors have a mod for, with all that would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub name: String,
    pub repositories: Vec<String>,
}

/// A way in to the entry.
#[derive(Clone, Debug, Default)]
pub struct Way {
    pub rule: &'static str,
    pub score: f64,
    /// The command that opens it, for a way that is no layout of its own.
    pub open: Option<String>,
    pub args: Dict,
    /// The mod it shows.
    pub of: String,
    pub title: Option<String>,
    /// Herdr's window with these parts in it.
    pub window: Option<Vec<Part>>,
    /// The mods in that window, and why they are where they are.
    pub with: Vec<String>,
    pub why: Vec<String>,
    /// The window that has to show first, by the mod and rule of its way.
    pub behind: Option<(String, &'static str)>,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// What the installation is remembered by.
    pub id: String,
    /// Told apart by it where names are taken.
    pub owner: String,
    /// The entry's folder.
    pub base: PathBuf,
    pub mods: IndexMap<String, ModFolder>,
    pub layouts: IndexMap<String, Value>,
    pub themes: IndexMap<String, PathBuf>,
    /// Folders with pictures, fonts and sounds.
    pub assets: IndexMap<String, Tree>,
    /// Pictures that its layouts name, by their path in the app home.
    pub pictures: BTreeMap<String, PathBuf>,
    /// Single files beside the mods' folders, which mods import, by their path in
    /// the folder `mods`.
    pub beside: BTreeMap<String, PathBuf>,
    pub keys: IndexMap<String, Dict>,
    /// The best first.
    pub ways: Vec<Way>,
    pub notes: Vec<String>,
    /// Mods found by their name alone.
    pub guesses: Vec<Foreign>,
    /// What has to be fetched before the plan is whole.
    pub fetch: Vec<Foreign>,
    pub choices: Vec<Choice>,
    /// The layout that the author calls the finished one.
    pub ready: Option<String>,
    /// Its documents, which say what else it needs.
    pub docs: String,
}

/// Makes plans.
pub struct Planner<'a> {
    pub shipped: &'a Shipped,
    pub index: &'a Index,
    pub shelf: &'a dyn Shelf,
}

/// More mods than any entry of the gallery brings; the largest has 57.
pub const MOST_MODS: usize = 150;
/// For reading one entry. The slowest of the gallery takes 3 s.
const TIME: Duration = Duration::from_secs(20);

impl Planner<'_> {
    pub fn plan(&self, entry: Entry<'_>) -> Result<Plan> {
        text::within(TIME, || self.plan_in_time(entry))?
    }

    fn plan_in_time(&self, entry: Entry<'_>) -> Result<Plan> {
        let base = base_of(entry.root, entry.path);
        let reader = Reader::default();
        let shipped = &self.shipped.mods;
        let package = match entry.kind {
            Kind::Mod => package(&reader, entry.root, &base, shipped),
            Kind::Layout => None,
        };
        let id = format!("{}/{}", entry.repository, entry.path);
        let id = id.trim_end_matches('/').to_owned();
        let Some(package) = package else {
            return Draft::new(self, entry, reader, id, base).finish();
        };
        // The source of a package that is finished elsewhere in the repository.
        let made = Entry {
            path: &package.folder,
            kind: Kind::Layout,
            layout_files: &package.layouts,
            ..entry
        };
        let base = base_of(entry.root, &package.folder);
        let mut plan = Draft::new(self, made, reader, id, base).finish()?;
        let place = match package.folder.as_str() {
            "" => "the top folder",
            folder => folder,
        };
        let note = format!(
            "this folder is the source of the finished package in {place}, which is what gets installed"
        );
        plan.notes.insert(0, note);
        Ok(plan)
    }
}

fn base_of(root: &Path, path: &str) -> PathBuf {
    match path {
        "" => root.to_owned(),
        path => root.join(path),
    }
}

impl ModFolder {
    /// The files with a text that the entry's folder does not have.
    pub fn changed(&self) -> BTreeMap<&str, &str> {
        let texts = self.extra.iter().filter_map(|(file, source)| match source {
            Source::Text(text) => Some((file.as_str(), text.as_str())),
            Source::File(_) => None,
        });
        texts.collect()
    }
}

impl Foreign {
    fn to_json(&self) -> Value {
        let mut out = json!({"mod": self.name, "repo": self.repository, "why": self.why});
        if self.is_companion {
            out["commit"] = json!(self.reference);
        } else {
            out["path"] = self.path.as_str().into();
        }
        out
    }
}

impl Way {
    fn to_json(&self) -> Value {
        let mut out = json!({"rule": self.rule, "score": self.score, "mod": self.of});
        if let Some(open) = &self.open {
            out["open"] = open.as_str().into();
            out["args"] = self.args.clone().into();
        }
        if let Some(title) = &self.title {
            out["title"] = title.as_str().into();
        }
        if let Some(parts) = &self.window {
            out["how"] = "window".into();
            out["parts"] = parts.iter().map(Part::to_json).collect();
            out["with"] = json!(self.with);
            out["why"] = json!(self.why);
        } else if self.open.is_none() {
            out["how"] = "none".into();
        }
        if let Some((of, rule)) = &self.behind {
            out["behind"] = json!([of, rule]);
        }
        out
    }
}

impl Plan {
    /// For tools and tests.
    pub fn to_json(&self) -> Value {
        let mods: Dict = self
            .mods
            .iter()
            .map(|(name, folder)| {
                let about = json!({
                    "dir": folder.folder, "meta": folder.about, "view": folder.has_view,
                    "hash": folder.hash, "dep": folder.needed, "repo": folder.repository,
                    "commit": folder.commit, "folder": folder.is_files_only,
                    "copy_of": folder.copy_of, "fixed": folder.is_fixed,
                    "changed": folder.changed(),
                });
                (name.clone(), about)
            })
            .collect();
        let foreign = |all: &[Foreign]| all.iter().map(Foreign::to_json).collect::<Value>();
        json!({
            "id": self.id,
            "mods": mods,
            "layouts": self.layouts,
            "themes": self.themes,
            "assets": self.assets.keys().collect::<Vec<_>>(),
            "keys": self.keys,
            "entries": self.ways.iter().map(Way::to_json).collect::<Value>(),
            "notes": self.notes,
            "guesses": foreign(&self.guesses),
            "fetch": foreign(&self.fetch),
            "pictures": self.pictures,
            "beside": self.beside,
            "ready": self.ready,
            "choices": self.choices.iter()
                .map(|choice| json!({"mod": choice.name, "repos": choice.repositories}))
                .collect::<Value>(),
        })
    }
}
