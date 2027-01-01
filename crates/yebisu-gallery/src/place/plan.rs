//! The plan of an installation: what goes where. Making it runs nothing of the
//! entry and writes nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::{
    code::Prints,
    docs::whole_name,
    files::{Reader, names},
    json::{self, Dict},
    layout::{Part, SKIP, is_node, refs},
    needs::{Index, Shelf, gather, named_in, owner_of},
    prune::prune,
    text::{self, Pattern, head, literal},
    ways::{add_ways, show_through},
};
use crate::{
    Error, Result,
    tree::{Room, Tree},
};

/// What Herdr ships with.
#[derive(Clone, Debug)]
pub struct Shipped {
    /// Herdr's own window, layouts/main.json.
    pub main: Value,
    pub mods: BTreeSet<String>,
    pub prints: Prints,
    /// The keys.json the app writes at its first start.
    pub keys: String,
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
        Ok(Self {
            main,
            mods: names(&mods).into_iter().collect(),
            prints: Prints::read(&mods),
            keys: text::read(&defaults.join(keys)).unwrap_or_else(|| "{}\n".to_owned()),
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
    /// Of these files: two entries that bring the same ones share a folder.
    pub hash: String,
    /// Why it is needed, if it is not the entry's own.
    pub needed: Option<String>,
    /// The other repository it comes from.
    pub repository: Option<String>,
}

/// A mod that comes from another repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreign {
    pub name: String,
    /// `owner/repository`.
    pub repository: String,
    pub path: String,
    pub why: String,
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
    pub keys: IndexMap<String, Dict>,
    /// The best first.
    pub ways: Vec<Way>,
    pub notes: Vec<String>,
    /// Mods found by their name alone.
    pub guesses: Vec<Foreign>,
    /// What has to be fetched before the plan is whole.
    pub fetch: Vec<Foreign>,
}

/// Makes plans.
pub struct Planner<'a> {
    pub shipped: &'a Shipped,
    pub index: &'a Index,
    pub shelf: &'a dyn Shelf,
}

/// A plan in the making.
pub(super) struct Draft<'a> {
    pub planner: &'a Planner<'a>,
    pub entry: Entry<'a>,
    pub reader: Reader,
    pub plan: Plan,
    /// The scripts of each mod.
    pub scripts: IndexMap<String, String>,
    pub docs: String,
    /// The entry's own mods.
    pub own: BTreeSet<String>,
    /// For everything it reads and brings.
    pub room: Room,
}

impl Draft<'_> {
    pub fn is_shipped(&self, name: &str) -> bool {
        self.planner.shipped.mods.contains(name)
    }

    pub fn script(&self, name: &str) -> &str {
        self.scripts.get(name).map_or("", String::as_str)
    }

    /// The scripts of a folder that may be the right one.
    pub fn look(&mut self, folder: &Path, root: &Path) -> Result<String> {
        Tree::list(folder, root, &mut self.room)?.scripts(folder, &mut self.room)
    }

    /// Reads a mod folder into the plan.
    pub fn take(&mut self, name: &str, folder: &Path, from: Taken<'_>) -> Result<()> {
        let root = from.root.unwrap_or(self.entry.root);
        let files = Tree::list(folder, root, &mut self.room)?;
        files.take_room(folder, &mut self.room)?;
        let scripts = files.scripts(folder, &mut self.room)?;
        self.scripts.insert(name.to_owned(), scripts);
        let taken = ModFolder {
            folder: folder.to_owned(),
            about: json::load_dict(&folder.join("mod.json")).unwrap_or_default(),
            has_view: folder.join("main.js").is_file(),
            hash: files.hash()?,
            files,
            needed: from.needed.map(str::to_owned),
            repository: from.repository.map(str::to_owned),
        };
        self.plan.mods.insert(name.to_owned(), taken);
        Ok(())
    }
}

/// Where a mod folder comes from.
#[derive(Clone, Copy, Default)]
pub(super) struct Taken<'a> {
    pub needed: Option<&'a str>,
    pub repository: Option<&'a str>,
    pub root: Option<&'a Path>,
}

impl Taken<'static> {
    pub const SAME_REPOSITORY: Self = Self {
        needed: Some("same repository"),
        repository: None,
        root: None,
    };
}

impl Planner<'_> {
    pub fn plan(&self, entry: Entry<'_>) -> Result<Plan> {
        let base = if entry.path.is_empty() {
            entry.root.to_owned()
        } else {
            entry.root.join(entry.path)
        };
        let id = format!("{}/{}", entry.repository, entry.path);
        let mut draft = Draft {
            planner: self,
            entry,
            reader: Reader::default(),
            plan: Plan {
                id: id.trim_end_matches('/').to_owned(),
                owner: owner_of(entry.repository).to_owned(),
                base,
                ..Plan::default()
            },
            scripts: IndexMap::new(),
            docs: String::new(),
            own: BTreeSet::new(),
            room: Room::default(),
        };
        draft.read()?;
        draft.complete()?;
        Ok(draft.plan)
    }
}

impl Draft<'_> {
    /// The entry's own files.
    fn read(&mut self) -> Result<()> {
        let base = self.plan.base.clone();
        let mods = base.join("mods");
        for name in names(&mods) {
            let folder = mods.join(&name);
            let is_mod = ["main.js", "link.js", "mod.json"]
                .iter()
                .any(|file| folder.join(file).is_file());
            if !SKIP.contains(&name.as_str()) && !name.starts_with('.') && is_mod {
                self.take(&name, &folder, Taken::default())?;
            }
        }
        for file in self.entry.layout_files {
            let layout = json::load(&self.entry.root.join(file));
            let name = file.rsplit('/').next().unwrap_or_default();
            let name = name.strip_suffix(".json").unwrap_or(name);
            match layout {
                Some(layout) if is_node(&layout) => {
                    self.plan.layouts.insert(name.to_owned(), layout);
                }
                Some(Value::Object(_)) if file.ends_with(".keys.json") => {
                    let note = format!("{file}: keys, not a layout");
                    self.plan.notes.push(note);
                }
                _ => {
                    let note = format!("{file}: not a layout tree");
                    self.plan.notes.push(note);
                }
            }
        }
        let themes = base.join("themes");
        for file in names(&themes) {
            let path = themes.join(&file);
            let Some(name) = file.strip_suffix(".json") else {
                continue;
            };
            let bytes = std::fs::metadata(&path).map_or(0, |about| about.len());
            self.room.take_bytes(&themes, bytes)?;
            if json::load_dict(&path).is_some() {
                self.plan.themes.insert(name.to_owned(), path);
            }
        }
        for name in self.assets(&base) {
            let folder = base.join(&name);
            let files = Tree::list(&folder, self.entry.root, &mut self.room)?;
            files.take_room(&folder, &mut self.room)?;
            self.plan.assets.insert(name, files);
        }
        self.own = self.plan.mods.keys().cloned().collect();
        self.plan.keys = self.keys(&base);
        let docs: Vec<String> = ["RECIPE.md", "README.md"]
            .iter()
            .filter_map(|file| text::read(&base.join(file)))
            .collect();
        self.docs = docs.join("\n");
        Ok(())
    }

    /// Folders beside the mods that a layout or a script names by path.
    fn assets(&self, base: &Path) -> Vec<String> {
        let layouts: Dict = self
            .plan
            .layouts
            .iter()
            .map(|(name, layout)| (name.clone(), layout.clone()))
            .collect();
        let scripts: Vec<&str> = self.scripts.values().map(String::as_str).collect();
        let text = json::dict_line(&layouts) + &scripts.join("\n");
        let is_used = |name: &str| {
            ["backgrounds", "fonts"].contains(&name)
                || Pattern::new(format!(
                    r#"["'`/]{}/[\w.-]+\.(png|jpe?g|webp|gif|svg|ttf|otf|mp3|wav|json)\b"#,
                    literal(name)
                ))
                .is_in(&text)
        };
        let is_other = |name: &str| {
            SKIP.contains(&name)
                || ["mods", "layouts", "themes"].contains(&name)
                || name.starts_with('.')
        };
        names(base)
            .into_iter()
            .filter(|name| !is_other(name) && base.join(name).is_dir() && is_used(name))
            .collect()
    }

    /// The bindings of its keys.json that are about this entry. Most files are a
    /// full copy of Herdr's own.
    fn keys(&self, base: &Path) -> IndexMap<String, Dict> {
        let mut keys = json::load_dict(&base.join("keys.json")).unwrap_or_default();
        // Some keep one set for each system in one file.
        let system = if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };
        if let Some(Value::Object(here)) = keys.get(system) {
            let has_keys = here.values().filter_map(Value::as_object).any(|keys| {
                keys.values()
                    .any(|action| action.is_string() || action.is_object())
            });
            if has_keys {
                keys = here.clone();
            }
        }
        let own: BTreeSet<&str> = self
            .own
            .iter()
            .chain(self.plan.layouts.keys())
            .map(String::as_str)
            .collect();
        let named: Vec<Pattern> = own.iter().map(|name| whole_name(name)).collect();
        let is_ours = |section: &str, action: &Value| {
            let of_mod = section.strip_prefix("mod:");
            let of_layout = section.strip_prefix("layout:").filter(|name| {
                self.entry.kind == Kind::Layout || self.plan.layouts.contains_key(*name)
            });
            if let Some(name) = of_mod.or(of_layout) {
                return own.contains(name);
            }
            let text = match action {
                Value::String(text) => text.clone(),
                other => json::line(other),
            };
            named.iter().any(|name| name.is_in(&text))
        };
        let mut out = IndexMap::new();
        for (section, binds) in &keys {
            let Value::Object(binds) = binds else {
                continue;
            };
            let binds: Dict = binds
                .iter()
                .filter(|(_, action)| action.is_string() || action.is_object())
                .filter(|(_, action)| is_ours(section, action))
                .map(|(chord, action)| (chord.clone(), action.clone()))
                .collect();
            if !binds.is_empty() {
                out.insert(section.clone(), binds);
            }
        }
        out
    }

    /// What it needs beside its own folders, and the ways in.
    fn complete(&mut self) -> Result<()> {
        // Mods its layouts show, then mods its code opens.
        let shown: BTreeSet<String> = self
            .plan
            .layouts
            .values()
            .flat_map(refs)
            .map(str::to_owned)
            .collect();
        let missing = shown
            .iter()
            .filter(|name| !self.own.contains(*name) && !self.is_shipped(name))
            .cloned()
            .collect();
        let mut lost = gather(self, missing, BTreeSet::new(), true)?;
        let (mut opened, mut beside) = (BTreeSet::new(), BTreeSet::new());
        for name in &self.own {
            let (opens, uses) = named_in(self.script(name));
            opened.extend(opens);
            beside.extend(uses);
        }
        for (name, why) in gather(self, opened, beside, false)? {
            lost.entry(name).or_insert(why);
        }
        let shown_by = match self.entry.kind {
            Kind::Mod => show_through(self)?,
            Kind::Layout => BTreeMap::new(),
        };
        self.note_needed();
        self.clean_layouts(&lost);
        let unseen: Vec<String> = lost
            .iter()
            .filter(|(name, why)| !shown.contains(*name) && *why != "not in the gallery")
            .map(|(name, why)| format!("{name} ({why})"))
            .collect();
        if !unseen.is_empty() {
            let note = format!("its code also opens {}", unseen.join(", "));
            self.plan.notes.push(head(&note, 920).to_owned());
        }
        if self.entry.kind == Kind::Mod {
            add_ways(self, shown_by);
        }
        Ok(())
    }

    fn note_needed(&mut self) {
        let needed: Vec<String> = self
            .plan
            .mods
            .iter()
            .filter_map(|(name, folder)| {
                let why = folder.needed.as_ref()?;
                Some(match &folder.repository {
                    Some(repository) => format!("{name} ({why}, {repository})"),
                    None => format!("{name} ({why})"),
                })
            })
            .collect();
        if !needed.is_empty() {
            let note = format!("also needs {}", needed.join(", "));
            self.plan.notes.push(note);
        }
    }

    /// Takes blocks out of the layouts that show a mod nobody has.
    fn clean_layouts(&mut self, lost: &BTreeMap<String, String>) {
        let names: Vec<String> = self.plan.layouts.keys().cloned().collect();
        for name in names {
            let Some(layout) = self.plan.layouts.get(&name) else {
                continue;
            };
            let gone: BTreeSet<String> = refs(layout)
                .into_iter()
                .filter(|other| {
                    !self.plan.mods.contains_key(*other)
                        && !self.is_shipped(other)
                        && !other.starts_with("frame-")
                })
                .map(str::to_owned)
                .collect();
            if !gone.is_empty() {
                let why: Vec<&str> = gone
                    .iter()
                    .map(|name| lost.get(name).map_or("not found", String::as_str))
                    .collect();
                let list: Vec<&str> = gone.iter().map(String::as_str).collect();
                let note = format!(
                    "layout {name} needs {}: left out ({})",
                    list.join(", "),
                    head(&why.join("; "), 600)
                );
                let pruned = prune(layout, &gone);
                self.plan.notes.push(note);
                self.plan.layouts.insert(name.clone(), pruned);
            }
            let mut args = Dict::new();
            args.insert("name".to_owned(), name.as_str().into());
            self.plan.ways.push(Way {
                rule: "layout",
                open: Some("layout.switch".to_owned()),
                args,
                ..Way::default()
            });
        }
    }
}

impl Foreign {
    fn to_json(&self) -> Value {
        json!({"mod": self.name, "repo": self.repository, "path": self.path, "why": self.why})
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
        })
    }
}
