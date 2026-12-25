//! Puts a plan into Herdr's app home and takes it out again.
//!
//! What an entry added is written down in `.gallery.json` before anything is
//! written, so that an installation cut short can be undone. Mod folders come
//! last, each renamed into place whole: the layouts that show them exist by
//! then, so the app docks nothing by itself.

mod copy;
mod keys;
mod rename;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use copy::{each_file, files_in, leads_out};
pub use rename::rename_text;

use crate::{
    Result, disk,
    place::{
        ModFolder, Plan, Shipped, Way,
        files::names,
        json::{self, Dict},
        layout::{Part, SIDES},
        slug, text,
        window::build,
    },
};

/// Layouts the app has by itself.
const SHIPPED_LAYOUTS: [&str; 3] = ["main", "terminals", "win98"];

/// What one entry added to the home.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// Not finished: it has to be undone.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// By the names they have in the entry.
    pub mods: IndexMap<String, InstalledMod>,
    pub layouts: IndexMap<String, String>,
    pub themes: IndexMap<String, bool>,
    /// Files, by their path in the home.
    pub assets: Vec<String>,
    /// Section and chord.
    pub keys: Vec<(String, String)>,
    /// The ways to open it, the best first.
    pub entries: Vec<Opener>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InstalledMod {
    /// Its folder in `mods`.
    pub to: String,
    pub hash: String,
    /// It was there already, from another entry.
    #[serde(default)]
    pub shared: bool,
}

/// A command of the app that shows an entry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opener {
    pub open: String,
    pub args: Dict,
    pub rule: String,
    #[serde(rename = "mod", skip_serializing_if = "String::is_empty")]
    pub of: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub type Records = IndexMap<String, Record>;

/// What becomes of the side that a mod's mod.json asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Docking {
    /// The app may dock the entry's own mods into the layout on screen.
    Own,
    /// It docks nothing: a layout of its own shows each of them.
    Never,
}

/// Herdr's app home.
#[derive(Clone, Debug)]
pub struct Home(PathBuf);

impl Home {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    fn records_file(&self) -> PathBuf {
        self.0.join(".gallery.json")
    }

    pub fn records(&self) -> Result<Records> {
        disk::read_json(&self.records_file())
    }

    fn keep(&self, records: &Records) -> Result<()> {
        if records.is_empty() {
            return disk::remove(&self.records_file());
        }
        disk::write_json(&self.records_file(), records)
    }

    fn mod_folder(&self, name: &str) -> PathBuf {
        self.0.join("mods").join(name)
    }

    fn layout_file(&self, name: &str) -> PathBuf {
        self.0.join("layouts").join(format!("{name}.json"))
    }

    fn theme_file(&self, name: &str) -> PathBuf {
        self.0.join("themes").join(format!("{name}.json"))
    }

    fn stage(&self) -> PathBuf {
        self.0.join(".gallery-stage")
    }

    /// Undoes what was cut short. Call it before anything else.
    pub fn repair(&self) -> Result<Vec<String>> {
        disk::remove(&self.stage())?;
        let records = self.records()?;
        let broken: Vec<String> = records
            .into_iter()
            .filter(|(_, record)| record.pending)
            .map(|(id, _)| id)
            .collect();
        for id in &broken {
            self.remove(id)?;
        }
        Ok(broken)
    }

    /// Installs a plan in the place of what the same entry had before.
    pub fn install(&self, plan: &Plan, shipped: &Shipped, docking: Docking) -> Result<Record> {
        for folder in ["mods", "layouts", "themes"] {
            fs::create_dir_all(self.0.join(folder))?;
        }
        self.remove(&plan.id)?;
        let installed = self.install_new(plan, shipped, docking);
        if installed.is_err() {
            disk::remove(&self.stage())?;
            self.remove(&plan.id)?;
        }
        installed
    }

    fn install_new(&self, plan: &Plan, shipped: &Shipped, docking: Docking) -> Result<Record> {
        let mut records = self.records()?;
        let job = Job::new(self, plan, shipped, &records)?;
        self.copy_mods(plan, &job, docking)?;
        let mut record = job.record.clone();
        record.pending = true;
        records.insert(plan.id.clone(), record);
        self.keep(&records)?;
        for (path, bytes) in &job.texts {
            disk::write(path, bytes)?;
        }
        for (from, to) in &job.copies {
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::copy(from, to)?;
        }
        for info in job.record.mods.values().filter(|info| !info.shared) {
            fs::rename(self.stage().join(&info.to), self.mod_folder(&info.to))?;
        }
        disk::remove(&self.stage())?;
        if let Some(keys) = &job.keys {
            disk::write_json(&self.0.join("keys.json"), keys)?;
        }
        records.insert(plan.id.clone(), job.record.clone());
        self.keep(&records)?;
        Ok(job.record)
    }

    /// Copies the mods beside the home's own ones, with their new names.
    fn copy_mods(&self, plan: &Plan, job: &Job<'_>, docking: Docking) -> Result<()> {
        disk::remove(&self.stage())?;
        for (name, folder) in &plan.mods {
            let Some(info) = job.record.mods.get(name).filter(|info| !info.shared) else {
                continue;
            };
            let to = self.stage().join(&info.to);
            copy::copy_folder(&folder.folder, &to, &folder.root)?;
            for (from, renamed) in job.mods.iter().filter(|(from, to)| from != to) {
                rename_in(&to, from, renamed)?;
            }
            undock(folder, &to, docking)?;
        }
        Ok(())
    }

    /// Takes out everything the entry added. The data its mods kept, in
    /// `data/<mod>`, is the person's and stays.
    pub fn remove(&self, id: &str) -> Result<Option<Record>> {
        let mut records = self.records()?;
        let Some(record) = records.shift_remove(id) else {
            return Ok(None);
        };
        keys::remove(&self.0.join("keys.json"), &record.keys)?;
        for name in record.layouts.values() {
            disk::remove(&self.layout_file(name))?;
            let state = self.0.join("layouts/.state").join(format!("{name}.json"));
            disk::remove(&state)?;
        }
        for info in record.mods.values() {
            let mut others = records.values().flat_map(|record| record.mods.values());
            if !others.any(|other| other.to == info.to) {
                disk::remove(&self.mod_folder(&info.to))?;
            }
        }
        for name in record.themes.keys() {
            disk::remove(&self.theme_file(name))?;
        }
        for file in &record.assets {
            disk::remove(&self.0.join(file))?;
            self.remove_empty_folders(file)?;
        }
        self.keep(&records)?;
        Ok(Some(record))
    }

    /// Takes the entry's keys out again and keeps the rest of it, for when Herdr
    /// refuses the whole file because of them.
    pub fn drop_keys(&self, id: &str) -> Result<()> {
        let mut records = self.records()?;
        if let Some(record) = records.get_mut(id) {
            keys::remove(&self.0.join("keys.json"), &record.keys)?;
            record.keys.clear();
            self.keep(&records)?;
        }
        Ok(())
    }

    /// The folder with what a mod saved, if it saved anything. An installation
    /// never touches it.
    pub fn data(&self, name: &str) -> Option<PathBuf> {
        let folder = self.0.join("data").join(name);
        (!files_in(&folder).is_empty()).then_some(folder)
    }

    /// The folders of an asset, as far as nothing else is in them.
    fn remove_empty_folders(&self, file: &str) -> Result<()> {
        let mut folder = Path::new(file).parent();
        while let Some(path) = folder.filter(|path| !path.as_os_str().is_empty()) {
            if fs::remove_dir(self.0.join(path)).is_err() {
                break;
            }
            folder = path.parent();
        }
        Ok(())
    }
}

/// Everything about to be written, worked out before the first change.
struct Job<'a> {
    home: &'a Home,
    record: Record,
    /// New names by old ones.
    mods: IndexMap<String, String>,
    texts: Vec<(PathBuf, Vec<u8>)>,
    copies: Vec<(PathBuf, PathBuf)>,
    keys: Option<Value>,
}

/// The first free name: with the owner, then with a number.
fn free_name(name: String, owner: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(&name) {
        return name;
    }
    let owned = format!("{name}-{owner}");
    let mut free = owned.clone();
    let mut count = 0;
    while taken.contains(&free) {
        count += 1;
        free = format!("{owned}-{count}");
    }
    free
}

impl<'a> Job<'a> {
    fn new(home: &'a Home, plan: &Plan, shipped: &Shipped, records: &Records) -> Result<Self> {
        let mut job = Self {
            home,
            record: Record {
                notes: plan.notes.clone(),
                ..Record::default()
            },
            mods: IndexMap::new(),
            texts: Vec::new(),
            copies: Vec::new(),
            keys: None,
        };
        let owner = slug(&plan.owner, 20);
        job.name_mods(plan, shipped, records, &owner);
        let themes = job.add_themes(plan, &owner)?;
        job.add_assets(plan);
        let layouts = job.add_layouts(plan, shipped, &themes, &owner)?;
        job.add_keys(plan, shipped, &layouts)?;
        Ok(job)
    }

    fn name_mods(&mut self, plan: &Plan, shipped: &Shipped, records: &Records, owner: &str) {
        let mut taken: BTreeSet<String> = names(&self.home.0.join("mods")).into_iter().collect();
        taken.extend(shipped.mods.iter().cloned());
        for (name, folder) in &plan.mods {
            let to = slug(name, 40);
            let is_same = records
                .values()
                .flat_map(|record| record.mods.values())
                .any(|other| other.to == to && other.hash == folder.hash);
            let to = if is_same {
                to
            } else {
                free_name(to, owner, &taken)
            };
            taken.insert(to.clone());
            self.mods.insert(name.clone(), to.clone());
            let info = InstalledMod {
                to,
                hash: folder.hash.clone(),
                shared: is_same,
            };
            self.record.mods.insert(name.clone(), info);
        }
    }

    fn new_name(&self, name: &str) -> String {
        self.mods.get(name).map_or(name, String::as_str).to_owned()
    }

    fn renamed(&self, value: &Value) -> Value {
        rename::rename_mods(value, &|name| self.new_name(name))
    }

    fn renamed_dict(&self, dict: &Dict) -> Dict {
        match self.renamed(&dict.clone().into()) {
            Value::Object(dict) => dict,
            _ => Dict::new(),
        }
    }

    /// Returns the themes that got another name.
    fn add_themes(&mut self, plan: &Plan, owner: &str) -> Result<IndexMap<String, String>> {
        let mut renamed = IndexMap::new();
        for (name, file) in &plan.themes {
            let body = text::read(file).unwrap_or_default();
            let body = body.strip_prefix('\u{feff}').unwrap_or(&body);
            let mut to = name.clone();
            let there = self.home.theme_file(&to);
            if there.exists() && json::load(&there) != json::load(file) {
                to = format!("{to}-{owner}");
            }
            if to != *name {
                renamed.insert(name.clone(), to.clone());
            }
            let path = self.home.theme_file(&to);
            if !path.exists() {
                self.texts.push((path, body.as_bytes().to_vec()));
                self.record.themes.insert(to, true);
            }
        }
        Ok(renamed)
    }

    fn add_assets(&mut self, plan: &Plan) {
        for name in &plan.assets {
            for file in files_in(&plan.base.join(name)) {
                let Ok(path) = file.strip_prefix(&plan.base) else {
                    continue;
                };
                let (Some(name), to) = (path.to_str(), self.home.0.join(path)) else {
                    continue;
                };
                if to.exists() {
                    let note = format!("{name} already there, kept");
                    self.record.notes.push(note);
                    continue;
                }
                self.record.assets.push(name.to_owned());
                self.copies.push((file, to));
            }
        }
    }

    /// Writes the entry's layouts and a window for its mods. Returns the names
    /// of the entry's own layouts.
    fn add_layouts(
        &mut self,
        plan: &Plan,
        shipped: &Shipped,
        themes: &IndexMap<String, String>,
        owner: &str,
    ) -> Result<IndexMap<String, String>> {
        let mut taken: BTreeSet<String> = names(&self.home.0.join("layouts"))
            .into_iter()
            .filter_map(|file| Some(file.strip_suffix(".json")?.to_owned()))
            .chain(SHIPPED_LAYOUTS.map(str::to_owned))
            .collect();
        let mut name_for = |name: &str| {
            let free = free_name(slug(name, 40), owner, &taken);
            taken.insert(free.clone());
            free
        };
        let mut own = IndexMap::new();
        for (name, layout) in &plan.layouts {
            let to = name_for(name);
            let mut layout = self.renamed(layout);
            rename_theme(&mut layout, themes);
            self.add_layout(&to, &layout)?;
            self.record.layouts.insert(name.clone(), to.clone());
            own.insert(name.clone(), to);
        }
        for way in &plan.ways {
            let opener = match &way.window {
                Some(parts) => {
                    let of = self.new_name(&way.of);
                    let parts: Vec<Part> =
                        parts.iter().map(|part| self.renamed_part(part)).collect();
                    let to = name_for(&format!("try-{of}"));
                    let title = format!("Try {of}");
                    self.add_layout(&to, &build(&shipped.main, &parts, &title))?;
                    let key = format!("+{} {of}", way.rule);
                    self.record.layouts.insert(key, to.clone());
                    switch_to(&to)
                }
                None => match self.opener(way, &own) {
                    Some(opener) => opener,
                    None => continue,
                },
            };
            let is_new = !self
                .record
                .entries
                .iter()
                .any(|other| other.open == opener.open && other.args == opener.args);
            if is_new {
                self.record.entries.push(Opener {
                    rule: way.rule.to_owned(),
                    of: way.of.clone(),
                    title: way.title.clone(),
                    ..opener
                });
            }
        }
        Ok(own)
    }

    fn renamed_part(&self, part: &Part) -> Part {
        Part {
            of: self.new_name(&part.of),
            props: part.props.as_ref().map(|props| self.renamed_dict(props)),
            ..part.clone()
        }
    }

    fn add_layout(&mut self, name: &str, layout: &Value) -> Result<()> {
        let mut text = serde_json::to_string_pretty(layout)?;
        text.push('\n');
        let path = self.home.layout_file(name);
        self.texts.push((path, text.into_bytes()));
        Ok(())
    }

    /// A way that is a command, with the names things have here.
    fn opener(&self, way: &Way, layouts: &IndexMap<String, String>) -> Option<Opener> {
        let open = way.open.as_deref()?;
        let mut args = self.renamed_dict(&way.args);
        let name = args.get("name").and_then(Value::as_str);
        let name = match open {
            "mod.open" => name.map(|name| self.new_name(name)),
            "layout.switch" => {
                name.map(|name| layouts.get(name).map_or(name, String::as_str).to_owned())
            }
            _ => None,
        };
        if ["mod.open", "layout.switch"].contains(&open) {
            args = Dict::new();
            args.insert("name".to_owned(), name.into());
        }
        let open = match open.split_once('.') {
            Some((head, command)) if !command.is_empty() && self.mods.contains_key(head) => {
                format!("{}.{command}", self.new_name(head))
            }
            _ => open.to_owned(),
        };
        Some(Opener {
            open,
            args,
            ..Opener::default()
        })
    }

    fn add_keys(
        &mut self,
        plan: &Plan,
        shipped: &Shipped,
        layouts: &IndexMap<String, String>,
    ) -> Result<()> {
        let window = self
            .record
            .layouts
            .iter()
            .find(|(name, _)| name.starts_with('+'));
        let only = layouts.values().next();
        let names = keys::Names {
            mods: &self.mods,
            layouts,
            window: window.map(|(_, to)| to.as_str()),
            only_layout: only
                .filter(|_| layouts.len() == 1 && self.record.entries.len() <= 1)
                .map(String::as_str),
        };
        let path = self.home.0.join("keys.json");
        let notes = &mut self.record.notes;
        let (added, keys) = keys::add(&path, &plan.keys, &names, &shipped.keys, notes)?;
        self.record.keys = added;
        self.keys = keys;
        Ok(())
    }
}

fn switch_to(layout: &str) -> Opener {
    let mut args = Dict::new();
    args.insert("name".to_owned(), layout.into());
    Opener {
        open: "layout.switch".to_owned(),
        args,
        ..Opener::default()
    }
}

fn rename_theme(layout: &mut Value, themes: &IndexMap<String, String>) {
    let rename = |theme: &mut Value| {
        if let Some(to) = theme.as_str().and_then(|name| themes.get(name)) {
            *theme = to.as_str().into();
        }
    };
    match layout.get_mut("theme") {
        Some(Value::Object(pair)) => pair.values_mut().for_each(rename),
        Some(theme) => rename(theme),
        None => {}
    }
}

/// Gives a mod its new name in all files that can name it.
fn rename_in(folder: &Path, from: &str, to: &str) -> Result<()> {
    for path in files_in(folder) {
        let name = path.to_string_lossy();
        if ![".js", ".mjs", ".json", ".md"]
            .iter()
            .any(|end| name.ends_with(end))
        {
            continue;
        }
        // Text that is not UTF-8 is left as it is.
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let renamed = rename_text(&text, from, to);
        if renamed != text {
            fs::write(&path, renamed)?;
        }
    }
    Ok(())
}

/// Keeps a mod from docking itself into the person's own layout. Helpers never
/// may.
fn undock(folder: &ModFolder, copied: &Path, docking: Docking) -> Result<()> {
    let place = folder.about.get("place").and_then(Value::as_str);
    let has_side = place.is_some_and(|place| SIDES.contains(&place));
    // The app docks a view without a word on its place on the right.
    let has_none = folder.has_view && !folder.about.contains_key("place");
    let is_docked = match docking {
        Docking::Own => folder.needed.is_some() && has_side,
        Docking::Never => has_side || has_none,
    };
    if !is_docked {
        return Ok(());
    }
    let path = copied.join("mod.json");
    let mut about = json::load_dict(&path).unwrap_or_else(|| folder.about.clone());
    about.insert("place".to_owned(), "none".into());
    disk::write_json(&path, &about)
}

#[cfg(test)]
#[path = "install_tests.rs"]
mod tests;
