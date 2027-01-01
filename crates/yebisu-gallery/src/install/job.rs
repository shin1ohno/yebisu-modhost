//! What an installation writes, worked out before anything changes: the names
//! things get here, the layouts that show them and the ways in.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde_json::Value;

use super::{
    InstalledMod, Opener, Record, SHIPPED_LAYOUTS, free_name, keys,
    rename::{self, Renames},
    stage::{View, naming_text},
};
use crate::{
    Error, Result, disk,
    place::{
        ModFolder, Plan, Shipped, Way,
        json::{self, Dict},
        layout::Part,
        slug, text,
        window::build,
    },
    tree::Tree,
};

/// Everything about to be written, worked out before the first change.
pub struct Job<'a> {
    view: &'a View<'a>,
    pub record: Record,
    /// New names by old ones.
    pub mods: IndexMap<String, String>,
    /// Files for the home, by their places.
    pub texts: Vec<(PathBuf, Vec<u8>)>,
    /// The same as copies of the entry's.
    pub copies: Vec<(PathBuf, PathBuf)>,
    pub keys: Option<Value>,
}

impl<'a> Job<'a> {
    pub fn new(view: &'a View<'a>, plan: &Plan, shipped: &Shipped) -> Result<Self> {
        let mut job = Self {
            view,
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
        job.name_mods(plan, shipped, &owner);
        let themes = job.add_themes(plan, &owner)?;
        job.add_assets(plan)?;
        let layouts = job.add_layouts(plan, shipped, &themes, &owner)?;
        job.add_keys(plan, shipped, &layouts)?;
        Ok(job)
    }

    fn name_mods(&mut self, plan: &Plan, shipped: &Shipped, owner: &str) {
        let records = &self.view.records;
        let mut taken: BTreeSet<String> = self.view.names("mods").into_iter().collect();
        taken.extend(shipped.mods.iter().cloned());
        let has_same = |to: &str, folder: &ModFolder| {
            let all = records.values().flat_map(|record| record.mods.values());
            all.filter(|other| other.to == to && !other.rewritten)
                .any(|other| other.hash == folder.hash)
        };
        for (name, folder) in &plan.mods {
            let to = slug(name, 40);
            let shared = has_same(&to, folder);
            let to = if shared {
                to
            } else {
                free_name(to, owner, &taken)
            };
            taken.insert(to.clone());
            self.mods.insert(name.clone(), to.clone());
            let info = InstalledMod {
                to,
                hash: folder.hash.clone(),
                shared,
                rewritten: false,
            };
            self.record.mods.insert(name.clone(), info);
        }
        // A folder that other names would be written into is this entry's alone.
        // Its own new name can be one that the next has to have written into it.
        let mentioned = mentioned(plan);
        loop {
            let is_named = |name: &&String| {
                let mut named = mentioned.get(*name).into_iter().flatten();
                named.any(|name| self.mods.get(name).is_some_and(|to| to != name))
            };
            let mods = self.record.mods.iter();
            let changed: Vec<String> = mods
                .filter(|(_, info)| !info.rewritten)
                .map(|(name, _)| name)
                .filter(is_named)
                .cloned()
                .collect();
            if changed.is_empty() {
                return;
            }
            for name in changed {
                let Some(info) = self.record.mods.get_mut(&name) else {
                    continue;
                };
                info.rewritten = true;
                if std::mem::take(&mut info.shared) {
                    info.to = free_name(info.to.clone(), owner, &taken);
                    taken.insert(info.to.clone());
                    self.mods.insert(name, info.to.clone());
                }
            }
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
    fn add_themes(
        &mut self,
        plan: &Plan,
        owner: &str,
    ) -> Result<IndexMap<String, String>> {
        let records = &self.view.records;
        let mut renamed = IndexMap::new();
        for (name, file) in &plan.themes {
            let body = text::read(file).unwrap_or_default();
            let body = body.strip_prefix('\u{feff}').unwrap_or(&body);
            let own = json::load(file);
            let is_other = |name: &String| {
                let there = self.view.home.theme_file(name);
                self.view.exists(&there) && json::load(&there) != own
            };
            let all = (1..).map(|count| format!("{name}-{owner}-{count}"));
            let mut all = [name.clone(), format!("{name}-{owner}")]
                .into_iter()
                .chain(all);
            let to = all.find(|name| !is_other(name)).unwrap_or_default();
            if to != *name {
                renamed.insert(name.clone(), to.clone());
            }
            let path = self.view.home.theme_file(&to);
            let is_there = self.view.exists(&path);
            if !is_there {
                self.texts.push((path, body.as_bytes().to_vec()));
            }
            // One that no entry brought is the person's.
            let mut others = records.values();
            if !is_there || others.any(|other| other.themes.contains_key(&to)) {
                self.record.themes.insert(to, true);
            }
        }
        Ok(renamed)
    }

    /// Their places are fixed, because scripts name them. Where something else
    /// is already, a picture stays as it is; anything that may be code or tell
    /// code what to do would be used here although nobody approved it for this
    /// entry.
    fn add_assets(&mut self, plan: &Plan) -> Result<()> {
        let records = &self.view.records;
        for (folder, files) in &plan.assets {
            for file in files.files() {
                let path = Path::new(folder).join(&file.below);
                let (Some(name), to) = (path.to_str(), self.view.home.0.join(&path)) else {
                    continue;
                };
                let of_entry = records
                    .values()
                    .any(|record| record.assets.iter().any(|other| other == name));
                if !self.view.exists(&to) {
                    self.record.assets.push(name.to_owned());
                    self.copies.push((file.path.clone(), to));
                } else if disk::is_same(&file.path, &to)? {
                    if of_entry {
                        self.record.assets.push(name.to_owned());
                    }
                } else if is_medium(&path) {
                    let note = format!("{name} already there, kept");
                    self.record.notes.push(note);
                } else {
                    return Err(Error::Taken(name.to_owned()));
                }
            }
        }
        Ok(())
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
        let mut taken: BTreeSet<String> = self
            .view
            .names("layouts")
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
        let path = self.view.home.layout_file(name);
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
            renames: Renames::new(&self.mods),
            layouts,
            window: window.map(|(_, to)| to.as_str()),
            only_layout: only
                .filter(|_| layouts.len() == 1 && self.record.entries.len() <= 1)
                .map(String::as_str),
        };
        let notes = &mut self.record.notes;
        let (added, keys) = keys::add(&self.view.keys, &plan.keys, &names, &shipped.keys, notes)?;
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

/// Pictures, sounds and fonts.
fn is_medium(path: &Path) -> bool {
    let media = [
        "avif", "gif", "jpeg", "jpg", "mp3", "ogg", "otf", "png", "ttf", "wav", "webp", "woff",
        "woff2",
    ];
    let end = path.extension().and_then(|end| end.to_str());
    end.is_some_and(|end| media.contains(&end.to_lowercase().as_str()))
}

/// For each mod, the mods of the plan that its files name so that a new name has to
/// be written into them.
fn mentioned(plan: &Plan) -> BTreeMap<&String, BTreeSet<String>> {
    let names: BTreeSet<String> = plan.mods.keys().cloned().collect();
    let of = |files: &Tree| {
        let texts = files.files().iter();
        let texts = texts.filter_map(|file| naming_text(&file.path));
        texts
            .flat_map(|text| Renames::mentioned(&names, &text))
            .collect()
    };
    let mods = plan.mods.iter();
    mods.map(|(name, folder)| (name, of(&folder.files))).collect()
}
