//! A new version of an entry, worked out and written beside the home's own files,
//! so that only names change when it comes in. Nothing that stops code may have to
//! wait for what an entry makes long.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{Docking, Home, Record, Records, job::Job, keys::Bindings, rename::Renames};
use crate::{
    Error, Result,
    disk::{self, files_in},
    place::{
        ModFolder, Plan, Shipped,
        files::names,
        json,
        layout::SIDES,
    },
};

/// More mods than any entry of the gallery brings; the largest has 57.
const MOST_MODS: usize = 150;
/// Folders of the home whose names decide what things are called.
const NAMED: [&str; 3] = ["mods", "layouts", "themes"];

/// What was in the home when a version was worked out.
#[derive(Debug, PartialEq)]
struct Seen {
    records: Records,
    names: [Vec<String>; 3],
    keys: Option<Vec<u8>>,
}

impl Seen {
    fn of(home: &Home) -> Result<Self> {
        Ok(Self {
            records: home.records()?,
            names: NAMED.map(|folder| names(&home.0.join(folder))),
            keys: fs::read(home.keys_file()).ok(),
        })
    }
}

/// The home without what the entry had in it before.
pub struct View<'a> {
    pub home: &'a Home,
    /// Of the other entries.
    pub records: Records,
    gone: BTreeSet<PathBuf>,
    pub keys: Bindings,
}

impl<'a> View<'a> {
    fn new(home: &'a Home, seen: &Seen, id: &str) -> Self {
        let mut records = seen.records.clone();
        let old = records.shift_remove(id).unwrap_or_default();
        Self {
            home,
            gone: home.belongings(&old, &records).into_iter().collect(),
            keys: Bindings::of(&home.keys_file()).without(&old),
            records,
        }
    }

    pub fn exists(&self, path: &Path) -> bool {
        path.exists() && !self.gone.contains(path)
    }

    /// The names in a folder of the home.
    pub fn names(&self, folder: &str) -> Vec<String> {
        let folder = self.home.0.join(folder);
        let mut names = names(&folder);
        names.retain(|name| !self.gone.contains(&folder.join(name)));
        names
    }
}

/// An entry that is ready to come in. Its files go when this is dropped.
pub struct Staged {
    home: Home,
    id: String,
    seen: Seen,
    record: Record,
    /// From beside the home's files to their places, in this order.
    moves: Vec<(PathBuf, PathBuf)>,
    keys: Option<Value>,
}

impl Drop for Staged {
    fn drop(&mut self) {
        // `repair` tries it again.
        let _ = disk::remove(&self.home.stage_folder());
    }
}

impl Home {
    /// Where an entry is made ready. Nothing there is ever loaded.
    pub(super) fn stage_folder(&self) -> PathBuf {
        self.0.join(".gallery-stage")
    }

    /// Takes as long as the entry is large. Only one at a time.
    pub fn stage(&self, plan: &Plan, shipped: &Shipped, docking: Docking) -> Result<Staged> {
        if plan.mods.len() > MOST_MODS {
            return Err(Error::TooMany(plan.mods.len()));
        }
        let seen = Seen::of(self)?;
        let stage = self.stage_folder();
        disk::remove(&stage)?;
        let view = View::new(self, &seen, &plan.id);
        let job = Job::new(&view, plan, shipped)?;
        let mut staged = Staged {
            home: self.clone(),
            id: plan.id.clone(),
            seen,
            record: job.record.clone(),
            moves: Vec::new(),
            keys: job.keys,
        };
        let mut files = (0..).map(|count| stage.join("files").join(format!("{count}")));
        let mut ready = |to: &Path| -> Result<PathBuf> {
            let from = files.next().unwrap_or_default();
            fs::create_dir_all(stage.join("files"))?;
            staged.moves.push((from.clone(), to.to_owned()));
            Ok(from)
        };
        for (to, bytes) in &job.texts {
            disk::write(&ready(to)?, bytes)?;
        }
        for (from, to) in &job.copies {
            fs::copy(from, ready(to)?)?;
        }
        // Mods come last: the layouts that show them exist by then, so the app
        // docks nothing by itself.
        let renames = Renames::new(&job.mods);
        for (name, folder) in &plan.mods {
            let Some(info) = job.record.mods.get(name).filter(|info| !info.shared) else {
                continue;
            };
            let to = stage.join("mods").join(&info.to);
            folder.files.copy(&to)?;
            if info.rewritten {
                rename_in(&to, &renames)?;
            }
            undock(folder, &to, docking)?;
            staged.moves.push((to, self.mod_folder(&info.to)));
        }
        Ok(staged)
    }

    /// Puts it in the place of what the same entry had before. Nothing if the home
    /// changed since it was made ready: then it has to be made ready again.
    pub fn put(&self, staged: &Staged) -> Result<Option<Record>> {
        if Seen::of(self)? != staged.seen {
            return Ok(None);
        }
        self.remove(&staged.id)?;
        let put = self.put_new(staged);
        if put.is_err() {
            self.remove(&staged.id)?;
        }
        put.map(Some)
    }

    fn put_new(&self, staged: &Staged) -> Result<Record> {
        for folder in NAMED {
            fs::create_dir_all(self.0.join(folder))?;
        }
        let mut records = self.records()?;
        let mut record = staged.record.clone();
        record.pending = true;
        records.insert(staged.id.clone(), record);
        self.keep(&records)?;
        for (from, to) in &staged.moves {
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::rename(from, to)?;
        }
        if let Some(keys) = &staged.keys {
            disk::write_json(&self.keys_file(), keys)?;
        }
        records.insert(staged.id.clone(), staged.record.clone());
        self.keep(&records)?;
        Ok(staged.record.clone())
    }

    /// Installs a plan in the place of what the same entry had before.
    pub fn install(&self, plan: &Plan, shipped: &Shipped, docking: Docking) -> Result<Record> {
        for _ in 0..MOST_TRIES {
            if let Some(record) = self.put(&self.stage(plan, shipped, docking)?)? {
                return Ok(record);
            }
        }
        Err(Error::Restless)
    }
}

/// How often an entry is made ready while the home changes all the time.
pub const MOST_TRIES: usize = 5;

/// The text of a file that can name a mod. Text that is not UTF-8 stays as it is.
pub fn naming_text(path: &Path) -> Option<String> {
    let name = path.to_string_lossy();
    let mut ends = [".js", ".mjs", ".json", ".md"].iter();
    ends.any(|end| name.ends_with(end))
        .then(|| fs::read_to_string(path).ok())?
}

/// Writes the new names into all files that can have the old ones.
fn rename_in(folder: &Path, renames: &Renames) -> Result<()> {
    for path in files_in(folder) {
        if let Some(text) = naming_text(&path).and_then(|text| renames.text(&text)) {
            fs::write(&path, text)?;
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

