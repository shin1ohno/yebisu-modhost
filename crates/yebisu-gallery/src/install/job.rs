//! What an installation writes, worked out before anything changes: the names
//! things get here, the layouts that show them and the ways in.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    InstalledMod, Known, Opener, Record, SHIPPED_LAYOUTS, free_name, keys,
    rename::{self, Renames},
    stage::{View, naming_text},
};
use crate::{
    Error, Result, disk,
    place::{
        ModFolder, Plan, Shipped, Source, Way,
        files::hex,
        json::{self, Dict},
        layout::Part,
        slug,
        tab_bar::{self, Panel},
        text,
        window::build,
    },
    setup::settings::app_home::{led_file, led_value},
};

/// Everything about to be written, worked out before the first change.
/// Herdr's tab bar with buttons for the entry's panels.
pub struct Bar {
    /// Its name in the app.
    pub to: String,
    /// The mod it is a copy of.
    pub of: String,
    pub code: String,
}

pub struct Job<'a> {
    view: &'a View<'a>,
    pub record: Record,
    /// New names by old ones.
    pub mods: IndexMap<String, String>,
    /// Files for the home, by their places.
    pub texts: Vec<(PathBuf, Vec<u8>)>,
    /// The same as copies of the entry's.
    pub copies: Vec<(PathBuf, PathBuf)>,
    /// Changed copies of Herdr's tab bar.
    pub bars: Vec<Bar>,
    /// Names that folders of mods have.
    taken: BTreeSet<String>,
    pub keys: Option<Value>,
}

impl<'a> Job<'a> {
    pub fn new(
        view: &'a View<'a>,
        plan: &Plan,
        shipped: &Shipped,
        known: Known<'_>,
    ) -> Result<Self> {
        let mut job = Self {
            view,
            record: Record {
                notes: plan.notes.clone(),
                ..Record::default()
            },
            mods: IndexMap::new(),
            texts: Vec::new(),
            copies: Vec::new(),
            bars: Vec::new(),
            taken: BTreeSet::new(),
            keys: None,
        };
        let owner = slug(&plan.owner, 20);
        job.name_mods(plan, shipped, &owner, known)?;
        let themes = job.add_themes(plan, &owner)?;
        job.add_assets(plan)?;
        let layouts = job.add_layouts(plan, shipped, &themes, &owner)?;
        job.add_keys(plan, shipped, &layouts)?;
        Ok(job)
    }

    fn name_mods(
        &mut self,
        plan: &Plan,
        shipped: &Shipped,
        owner: &str,
        known: Known<'_>,
    ) -> Result<()> {
        let records = &self.view.records;
        let mut taken: BTreeSet<String> = self.view.names("mods").into_iter().collect();
        taken.extend(shipped.mods.iter().cloned());
        let has_same = |to: &str, folder: &ModFolder| {
            let all = records.values().flat_map(|record| record.mods.values());
            all.filter(|other| other.to == to && !other.rewritten)
                .any(|other| other.hash == folder.hash)
        };
        for (name, folder) in &plan.mods {
            // What a step made for it is no other entry's.
            let is_own = known.made.is_some_and(|made| made.contains_key(name));
            let had = known.names.and_then(|names| names.get(name));
            let had = had.filter(|had| !folder.is_fixed && !taken.contains(*had));
            let (to, shared) = if folder.is_fixed {
                // Others import from it by this name.
                let shared = !is_own && has_same(name, folder);
                if !shared && taken.contains(name) {
                    return Err(Error::Taken(format!("mods/{name}")));
                }
                (name.clone(), shared)
            } else if let Some(had) = had {
                (had.clone(), false)
            } else {
                let to = slug(name, 40);
                match known.made.is_none() && has_same(&to, folder) {
                    true => (to, true),
                    false => (free_name(to, owner, &taken), false),
                }
            };
            taken.insert(to.clone());
            self.mods.insert(name.clone(), to.clone());
            let info = InstalledMod {
                to,
                hash: folder.hash.clone(),
                shared,
                rewritten: is_own,
                from: folder.repository.clone(),
                commit: folder.commit.clone(),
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
                self.taken = taken;
                return Ok(());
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
    fn add_themes(&mut self, plan: &Plan, owner: &str) -> Result<IndexMap<String, String>> {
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
                } else if is_as_installed(&file.path, &to)? {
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
        let beside = plan.beside.iter();
        let beside = beside.map(|(name, file)| (format!("mods/{name}"), file));
        let pictures = plan.pictures.iter();
        let pictures = pictures.map(|(name, file)| (name.clone(), file));
        for (name, file) in beside.chain(pictures) {
            let to = self.view.home.0.join(&name);
            let of_entry = records.values().any(|record| record.assets.contains(&name));
            if self.record.assets.contains(&name) {
                continue;
            } else if !self.view.exists(&to) {
                self.record.assets.push(name);
                self.copies.push((file.clone(), to));
            } else if is_as_installed(file, &to)? {
                if of_entry {
                    self.record.assets.push(name);
                }
            } else if !is_medium(Path::new(&name)) {
                return Err(Error::Taken(name));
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
        let windows = plan.ways.iter().filter(|way| way.window.is_some());
        let windows: BTreeMap<(String, &str), String> = windows
            .map(|way| {
                let name = name_for(&format!("try-{}", self.new_name(&way.of)));
                ((way.of.clone(), way.rule), name)
            })
            .collect();
        for way in &plan.ways {
            let opener = match &way.window {
                Some(parts) => {
                    let of = self.new_name(&way.of);
                    let parts: Vec<Part> =
                        parts.iter().map(|part| self.renamed_part(part)).collect();
                    let name = windows.get(&(way.of.clone(), way.rule));
                    let to = name.cloned().unwrap_or_default();
                    let title = format!("Try {of}");
                    let version = shipped.version.as_deref();
                    let mut layout = build(&shipped.main, &parts, &title, version);
                    self.add_tab_bar(&mut layout, &parts, plan, shipped);
                    self.add_layout(&to, &layout)?;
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
                let behind = way
                    .behind
                    .as_ref()
                    .filter(|_| opener.open != "layout.switch");
                self.record.entries.push(Opener {
                    rule: way.rule.to_owned(),
                    of: way.of.clone(),
                    title: way.title.clone(),
                    layout: behind.and_then(|behind| windows.get(behind).cloned()),
                    ..opener
                });
            }
        }
        Ok(own)
    }

    /// Puts a tab bar with buttons for this layout's own panels into it, where
    /// Herdr's own bar stands.
    fn add_tab_bar(&mut self, layout: &mut Value, parts: &[Part], plan: &Plan, shipped: &Shipped) {
        let own = tab_bar::panels(layout);
        let tabs = tab_bar::tabs(layout).cloned().unwrap_or_default();
        let of = tabs.get("mod").and_then(Value::as_str).unwrap_or_default();
        let Some((_, first)) = own.first().filter(|_| shipped.mods.contains(of)) else {
            return;
        };
        let old_name = |to: &String| {
            let mut names = self.mods.iter().filter(|(_, new)| *new == to);
            names.next().map_or(to, |(old, _)| old).clone()
        };
        let panels = own.iter().map(|(id, to)| {
            let name = old_name(to);
            let folder = plan.mods.get(&name);
            let title = folder.and_then(|folder| folder.about.get("title")?.as_str());
            let title = title.filter(|title| !title.is_empty());
            let label = title.map_or_else(|| capitalized(to), str::to_owned);
            let drawings = folder.map_or(Path::new(""), |folder| &folder.folder);
            // It has a button already if it stands beside the tabs.
            let mut beside = parts.iter().filter(|part| part.at == "tabs-beside");
            Panel {
                id: id.clone(),
                label: text::head(&label, 16).to_owned(),
                icon: tab_bar::icon(drawings, &name, to, id),
                has_button: !beside.any(|part| part.of == *to),
            }
        });
        let panels: Vec<Panel> = panels.collect();
        let code = text::read(&shipped.folder.join(of).join("main.js"));
        let Some(code) = code.and_then(|code| tab_bar::bar(&code, &panels)) else {
            return;
        };
        let names = (0..).map(|count| match count {
            0 => format!("tabs-{first}"),
            count => format!("tabs-{first}-{count}"),
        });
        let mut names = names.filter(|name| !self.taken.contains(name));
        let to = names.next().unwrap_or_default();
        self.taken.insert(to.clone());
        let mut tabs = tabs.clone();
        tabs.insert("mod".to_owned(), to.as_str().into());
        tab_bar::set_tabs(layout, tabs);
        let info = InstalledMod {
            to: to.clone(),
            hash: hex(&Sha256::digest(&code)),
            ..InstalledMod::default()
        };
        self.record.mods.insert(to.clone(), info);
        let labels: Vec<&str> = panels
            .iter()
            .filter(|panel| panel.has_button)
            .map(|panel| panel.label.as_str())
            .collect();
        let what = if labels.is_empty() {
            "keeps its panel open per space".to_owned()
        } else {
            format!("has a button for {}", labels.join(", "))
        };
        let note = format!("the tab bar of this layout {what}");
        self.record.notes.push(note);
        let of = of.to_owned();
        self.bars.push(Bar { to, of, code });
    }

    fn renamed_part(&self, part: &Part) -> Part {
        Part {
            of: self.new_name(&part.of),
            props: part.props.as_ref().map(|props| self.renamed_dict(props)),
            ..part.clone()
        }
    }

    fn add_layout(&mut self, name: &str, layout: &Value) -> Result<()> {
        let mut text = serde_json::to_string_pretty(&led_value(layout))?;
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
            shown: if layouts.is_empty() {
                let made = self.record.layouts.iter();
                let made = made.filter(|(name, _)| name.starts_with('+'));
                made.map(|(_, to)| to.as_str()).collect()
            } else {
                layouts.values().map(String::as_str).collect()
            },
        };
        let notes = &mut self.record.notes;
        let wanted = plan.keys.iter().map(|(section, keys)| {
            let keys = keys.iter();
            let keys = keys.map(|(key, action)| (key.clone(), led_value(action)));
            (section.clone(), keys.collect())
        });
        let wanted = wanted.collect();
        let (added, keys) = keys::add(&self.view.keys, &wanted, &names, &shipped.keys, notes)?;
        (self.record.keys, self.record.lent) = (added.keys, added.lent);
        self.keys = keys;
        Ok(())
    }
}

/// Whether an entry's file is there as it would be installed.
fn is_as_installed(from: &Path, to: &Path) -> Result<bool> {
    match led_file(from, from.file_name().unwrap_or_default().as_ref()) {
        Some(text) => Ok(std::fs::read(to).is_ok_and(|there| there == text.as_bytes())),
        None => disk::is_same(from, to),
    }
}

fn capitalized(name: &str) -> String {
    let name = name.replace('-', " ").to_lowercase();
    let mut chars = name.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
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
    let of = |folder: &ModFolder| {
        let own = folder.files.files().iter();
        let own = own.filter_map(|file| naming_text(&file.path));
        let extra = folder.extra.values().filter_map(|source| match source {
            Source::File(path) => naming_text(path),
            Source::Text(text) => Some(text.clone()),
        });
        own.chain(extra)
            .flat_map(|text| Renames::mentioned(&names, &text))
            .collect()
    };
    let mods = plan.mods.iter();
    mods.map(|(name, folder)| (name, of(folder))).collect()
}
