//! A new version of an entry, worked out and written beside the home's own files,
//! so that only names change when it comes in. Nothing that stops code may have to
//! wait for what an entry makes long.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use super::{
    Docking, Home, Known, Names, Record, Records, job::Job, keys::Bindings, rename::Renames,
};
use crate::{
    Error, Result,
    disk::{self, files_in},
    place::{
        self, Plan, Shipped, Source,
        files::names,
        json::{self, Dict},
        layout::SIDES,
    },
    setup::settings::app_home::led_file,
    tree::{Room, Tree},
};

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

impl Staged {
    /// What will be written down of it.
    pub fn record(&self) -> &Record {
        &self.record
    }

    /// Gives the files of its mods the text that `other` has for them, if it has one.
    pub fn write_others(&self, other: &dyn Fn(&Path) -> Option<String>) -> Result<()> {
        let mods = self.moves.iter().map(|(from, _)| from);
        for path in mods
            .filter(|from| from.is_dir())
            .flat_map(|from| files_in(from))
        {
            if let Some(text) = other(&path) {
                fs::write(path, text)?;
            }
        }
        Ok(())
    }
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

    /// The names that the mods of an entry would get now. An error where it cannot come
    /// in, because something else has its place. Writes nothing.
    pub fn names(&self, plan: &Plan, shipped: &Shipped, known: Known<'_>) -> Result<Names> {
        few_enough(plan)?;
        let view = View::new(self, &Seen::of(self)?, &plan.id);
        let job = Job::new(&view, plan, shipped, known)?;
        let all = plan.mods.keys();
        let all =
            all.filter_map(|name| Some((name.clone(), job.record.mods.get(name)?.to.clone())));
        Ok(all.collect())
    }

    /// Takes as long as the entry is large. Only one at a time.
    pub fn stage(
        &self,
        plan: &Plan,
        shipped: &Shipped,
        docking: Docking,
        known: Known<'_>,
    ) -> Result<Staged> {
        few_enough(plan)?;
        let seen = Seen::of(self)?;
        let stage = self.stage_folder();
        disk::remove(&stage)?;
        let view = View::new(self, &seen, &plan.id);
        let job = Job::new(&view, plan, shipped, known)?;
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
            let ready = ready(to)?;
            fs::copy(from, &ready)?;
            if let Some(text) = led_file(from, from.file_name().unwrap_or_default().as_ref()) {
                fs::write(ready, text)?;
            }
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
            put_over(&folder.extra, &to)?;
            if let Some(of) = &folder.copy_of {
                make_own(&to, of, &info.to, shipped)?;
            }
            if info.rewritten {
                rename_in(&to, &renames)?;
            }
            lead_in(&to)?;
            let made = known.made.and_then(|made| made.get(name));
            for (file, from) in made.into_iter().flatten() {
                put_made(from, &to.join(file))?;
            }
            let is_helper = folder.needed.is_some();
            undock(&folder.about, folder.has_view, is_helper, &to, docking)?;
            staged.moves.push((to, self.mod_folder(&info.to)));
        }
        for bar in &job.bars {
            let to = stage.join("mods").join(&bar.to);
            let from = shipped.folder.join(&bar.of);
            Tree::list(&from, &shipped.folder, &mut Room::default())?.copy(&to)?;
            disk::write(&to.join("main.js"), bar.code.as_bytes())?;
            make_own(&to, &bar.of, &bar.to, shipped)?;
            let about = json::load_dict(&to.join("mod.json")).unwrap_or_default();
            undock(&about, true, true, &to, docking)?;
            staged.moves.push((to, self.mod_folder(&bar.to)));
        }
        Ok(staged)
    }

    /// Puts it in the place of what the same entry had before. Nothing if the home
    /// changed since it was made ready: then it has to be made ready again. It counts as
    /// cut short until [`finish`](Self::finish).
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
        let pending = Record {
            pending: true,
            ..staged.record.clone()
        };
        records.insert(staged.id.clone(), pending);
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
        Ok(staged.record.clone())
    }

    /// Installs a plan in the place of what the same entry had before.
    pub fn install(&self, plan: &Plan, shipped: &Shipped, docking: Docking) -> Result<Record> {
        for _ in 0..MOST_TRIES {
            let staged = self.stage(plan, shipped, docking, Known::default())?;
            if let Some(record) = self.put(&staged)? {
                self.finish(&plan.id)?;
                return Ok(record);
            }
        }
        Err(Error::Restless)
    }
}

fn few_enough(plan: &Plan) -> Result<()> {
    match plan.mods.len() {
        count if count > place::MOST_MODS => Err(Error::TooMany(count)),
        _ => Ok(()),
    }
}

/// How often an entry is made ready while the home changes all the time.
pub const MOST_TRIES: usize = 5;

/// What steps of the entry made for its mods: for each mod the files and folders by
/// their path in it, and where they are.
pub type Made = BTreeMap<String, BTreeMap<String, PathBuf>>;

/// The largest file of a step that is copied.
const MOST_COPIED: u64 = 1 << 20;

/// A folder is not copied: a step can make one with thousands of files.
fn put_made(from: &Path, to: &Path) -> Result<()> {
    disk::remove(to)?;
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    let about = fs::metadata(from)?;
    if about.is_dir() || about.len() > MOST_COPIED {
        symlink(from, to)?;
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

/// Writes files over those of a folder that was copied.
fn put_over(files: &BTreeMap<String, Source>, folder: &Path) -> Result<()> {
    for (file, source) in files {
        let to = folder.join(file);
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        match source {
            Source::File(from) => drop(fs::copy(from, to)?),
            Source::Text(text) => fs::write(to, text)?,
        }
    }
    Ok(())
}

/// What `mod.clone` does to the files of a copy of one of Herdr's mods.
fn make_own(folder: &Path, of: &str, to: &str, shipped: &Shipped) -> Result<()> {
    rename_in(folder, &Renames::new([(&of.to_owned(), &to.to_owned())]))?;
    let path = folder.join("mod.json");
    let mut about = json::load_dict(&path).unwrap_or_default();
    let version = shipped.version.as_deref().unwrap_or_default();
    let from = json!({"name": of, "version": version});
    about.insert("cloned_from".to_owned(), from);
    disk::write_json(&path, &about)
}

/// The text of a file that can name a mod. Text that is not UTF-8 stays as it is.
pub fn naming_text(path: &Path) -> Option<String> {
    let name = path.to_string_lossy();
    let mut ends = [
        ".bash", ".cjs", ".js", ".json", ".md", ".mjs", ".py", ".sh", ".ts", ".zsh",
    ]
    .iter();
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

/// Lets the paths to Herdr's usual folder in all texts of a mod lead to the iPad's.
fn lead_in(folder: &Path) -> Result<()> {
    for path in files_in(folder) {
        let below = path.strip_prefix(folder).unwrap_or(&path);
        if let Some(text) = led_file(&path, below) {
            fs::write(&path, text)?;
        }
    }
    Ok(())
}

/// Keeps a mod from docking itself into the person's own layout. Helpers never
/// may.
fn undock(
    about: &Dict,
    has_view: bool,
    is_helper: bool,
    copied: &Path,
    docking: Docking,
) -> Result<()> {
    let place = about.get("place").and_then(Value::as_str);
    let has_side = place.is_some_and(|place| SIDES.contains(&place));
    // The app docks a view without a word on its place on the right.
    let has_none = has_view && !about.contains_key("place");
    let is_docked = match docking {
        Docking::Own => is_helper && has_side,
        Docking::Never => has_side || has_none,
    };
    if !is_docked {
        return Ok(());
    }
    let path = copied.join("mod.json");
    let mut about = json::load_dict(&path).unwrap_or_else(|| about.clone());
    about.insert("place".to_owned(), "none".into());
    disk::write_json(&path, &about)
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
