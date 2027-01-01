//! A plan in the making: the entry's own files, then what it needs beside them.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use indexmap::IndexMap;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    beside::{find_theme, pictures, theme_names, without_themes},
    borrow::{self, Files, Source, complete},
    docs::{flow, whole_name},
    files::{Reader, hex, names},
    json::{self, Dict},
    layout::{SKIP, is_node, refs, walk},
    names::piece,
    needs::{asked, gather, named_in, owner_of},
    patches::{self, Ask},
    plan::{Entry, Kind, MOST_MODS, ModFolder, Plan, Planner, Way},
    prune::{Stood, prune},
    set::{ready_layout, with_guides},
    snippets,
    text::{self, Pattern, head, literal, patterns},
    ways::{add_ways, principal, show_through},
};
use crate::{
    Error, Result,
    tree::{Room, Tree},
};

patterns! {
    SHOWS_A_NODE = r#"\A(?:\{"command": ")?layout\.(?:toggle|show|hide|select)\b"#;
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
    /// Mods that came only for the author's finished layout.
    pub of_the_set: BTreeSet<String>,
    /// For everything it reads and brings.
    pub room: Room,
}

/// Where a mod folder comes from.
#[derive(Clone, Copy, Default)]
pub(super) struct Taken<'a> {
    pub needed: Option<&'a str>,
    pub repository: Option<&'a str>,
    pub commit: Option<&'a str>,
    pub root: Option<&'a Path>,
}

impl Taken<'static> {
    pub const SAME_REPOSITORY: Self = Self {
        needed: Some("same repository"),
        repository: None,
        commit: None,
        root: None,
    };
}

impl<'a> Draft<'a> {
    pub fn new(
        planner: &'a Planner<'a>,
        entry: Entry<'a>,
        reader: Reader,
        id: String,
        base: PathBuf,
    ) -> Self {
        Self {
            planner,
            entry,
            reader,
            plan: Plan {
                id,
                owner: owner_of(entry.repository).to_owned(),
                base,
                ..Plan::default()
            },
            scripts: IndexMap::new(),
            docs: String::new(),
            own: BTreeSet::new(),
            of_the_set: BTreeSet::new(),
            room: Room::default(),
        }
    }

    pub fn finish(mut self) -> Result<Plan> {
        self.read()?;
        self.complete()?;
        self.borrow()?;
        self.plan.docs = self.docs;
        Ok(self.plan)
    }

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
            extra: Files::new(),
            needed: from.needed.map(str::to_owned),
            repository: from.repository.map(str::to_owned),
            commit: from.commit.map(str::to_owned),
            root: root.to_owned(),
            is_files_only: false,
            copy_of: None,
            lacks: Vec::new(),
            is_fixed: false,
        };
        self.plan.mods.insert(name.to_owned(), taken);
        Ok(())
    }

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
        if self.plan.mods.len() > MOST_MODS {
            return Err(Error::TooMany(self.plan.mods.len()));
        }
        for file in self.entry.layout_files {
            let path = self.entry.root.join(file);
            match json::load(&path) {
                Some(layout) if is_node(&layout) => {
                    let folder = path.parent().unwrap_or(self.entry.root);
                    let pictures = pictures(&layout, folder, &base);
                    self.plan.pictures.extend(pictures);
                    self.plan.layouts.insert(layout_name(file), layout);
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
            if let Some(name) = file.strip_suffix(".json") {
                self.take_theme(name, path)?;
            }
        }
        let layouts: Vec<String> = self.plan.layouts.keys().cloned().collect();
        for name in layouts {
            let gone = self.find_themes(&name)?;
            if !gone.is_empty() {
                let gone: Vec<String> = gone.into_iter().collect();
                let note = format!(
                    "layout {name}: the theme {} is not part of it, so it shows in the theme that is set",
                    gone.join(", ")
                );
                self.plan.notes.push(note);
            }
        }
        self.own = self.plan.mods.keys().cloned().collect();
        self.plan.keys = self.keys(&base);
        let docs: Vec<String> = ["RECIPE.md", "README.md"]
            .iter()
            .filter_map(|file| text::read_doc(&base.join(file)))
            .collect();
        self.docs = with_guides(docs.join("\n"), &base, self.entry.root);
        self.make_ready()
    }

    fn take_theme(&mut self, name: &str, path: PathBuf) -> Result<()> {
        let bytes = std::fs::metadata(&path).map_or(0, |about| about.len());
        self.room.take_bytes(&path, bytes)?;
        if json::load_dict(&path).is_some() {
            self.plan.themes.insert(name.to_owned(), path);
        }
        Ok(())
    }

    /// Finds the themes that a layout names outside the entry's own folder, and
    /// takes the names out of it that nobody has. Returns these.
    fn find_themes(&mut self, layout: &str) -> Result<BTreeSet<String>> {
        let Some(tree) = self.plan.layouts.get(layout) else {
            return Ok(BTreeSet::new());
        };
        let shipped = &self.planner.shipped.themes;
        let mut gone = BTreeSet::new();
        for name in theme_names(tree) {
            if text::is_over() {
                return Err(Error::TooSlow);
            }
            if shipped.contains(&name) || self.plan.themes.contains_key(&name) {
                continue;
            }
            match find_theme(&name, self.entry.root, &self.plan.base) {
                Some(path) => self.take_theme(&name, path)?,
                None => drop(gone.insert(name)),
            }
        }
        if let Some(tree) = self.plan.layouts.get_mut(layout)
            && !gone.is_empty()
        {
            without_themes(tree, &gone);
        }
        Ok(gone)
    }

    /// The layout that the documents say shows the whole set is the first way in.
    fn make_ready(&mut self) -> Result<()> {
        if self.entry.kind == Kind::Layout {
            return Ok(());
        }
        let root = self.entry.root;
        let folders = self.reader.folders(root);
        let ready = ready_layout(
            &self.reader,
            root,
            &self.docs,
            &self.own,
            &self.planner.shipped.mods,
            &|name| folders.contains_key(name),
        );
        let Some((file, layout)) = ready else {
            return Ok(());
        };
        let path = root.join(&file);
        let pictures = pictures(&layout, path.parent().unwrap_or(root), root);
        self.plan.pictures.extend(pictures);
        let name = layout_name(&file);
        self.plan.layouts.insert(name.clone(), layout);
        self.find_themes(&name)?;
        self.plan.ready = Some(name);
        let note = format!(
            "its documents call {file} the finished layout of the set, so that one is shown first"
        );
        self.plan.notes.push(note);
        Ok(())
    }

    /// Folders beside the mods that a layout or a script names by path, those of
    /// borrowed mods too.
    fn assets(&self) -> Vec<String> {
        let base = &self.plan.base;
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
                    r#"["'`/]{}/(?:[\w.-]+/)*(?:[\w.-]+|[^\n"'`]{{0,80}}\}})\.(png|jpe?g|webp|gif|svg|ttf|otf|mp3|wav|json)\b"#,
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
        let is_layout = self.entry.kind == Kind::Layout;
        // The panels of its own layouts.
        let panels: BTreeSet<&str> = self
            .plan
            .layouts
            .values()
            .filter(|_| is_layout)
            .flat_map(walk)
            .filter_map(|way| json::text(way.last()?.node, "id"))
            .filter(|id| *id != "root")
            .collect();
        let panels: Vec<Pattern> = panels
            .into_iter()
            .map(|id| Pattern::new(format!(r#"[":]{}(?:"|$)"#, literal(id))))
            .collect();
        let is_ours = |section: &str, action: &Value| {
            let of_mod = section.strip_prefix("mod:");
            let of_layout = section
                .strip_prefix("layout:")
                .filter(|name| is_layout || self.plan.layouts.contains_key(*name));
            if let Some(name) = of_mod.or(of_layout) {
                return own.contains(name);
            }
            let text = match action {
                Value::String(text) => text.clone(),
                other => json::line(other),
            };
            is_layout && SHOWS_A_NODE.is_in(&text) && panels.iter().any(|id| id.is_in(&text))
                || named.iter().any(|name| name.is_in(&text))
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
        if self.plan.ready.is_some() {
            let mods = self.plan.mods.keys();
            self.of_the_set = mods
                .filter(|name| !self.own.contains(*name))
                .cloned()
                .collect();
        }
        let (mut opened, mut beside) = (BTreeSet::new(), BTreeSet::new());
        for name in &self.own {
            let (opens, uses) = named_in(self.script(name));
            opened.extend(opens);
            beside.extend(uses);
        }
        let folders = self.reader.folders(self.entry.root);
        let others = folders
            .keys()
            .filter(|name| !self.own.contains(*name) && !self.is_shipped(name));
        beside.extend(asked(&flow(&self.docs), &others.cloned().collect()));
        for (name, why) in gather(self, opened, beside, false)? {
            lost.entry(name).or_insert(why);
        }
        let shown_by = match self.entry.kind {
            Kind::Mod => {
                let shown_by = show_through(self)?;
                self.take_copies()?;
                shown_by
            }
            Kind::Layout => BTreeMap::new(),
        };
        let base = self.plan.base.clone();
        for name in self.assets() {
            let folder = base.join(&name);
            let files = Tree::list(&folder, self.entry.root, &mut self.room)?;
            files.take_room(&folder, &mut self.room)?;
            self.plan.assets.insert(name, files);
        }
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

    /// Copies of Herdr's mods with the entry's changes in, where the documents ask
    /// for one: as a patch, or as code to paste.
    fn take_copies(&mut self) -> Result<()> {
        let shipped = self.planner.shipped;
        let views: Vec<&String> = self
            .own
            .iter()
            .filter(|name| self.plan.mods.get(*name).is_some_and(|of| of.has_view))
            .collect();
        let lead = principal(&views, self.entry.path, self.entry.repository, &self.docs);
        let lead = lead.or_else(|| self.own.first().cloned());
        let folders = shipped.mods.iter();
        let folders = folders.map(|name| (name.clone(), shipped.folder.join(name)));
        let folders = folders.collect();
        let mut have: BTreeSet<String> = self.plan.mods.keys().cloned().collect();
        let base = self.plan.base.clone();
        let (mut got, mut lost) = patches::find(&Ask {
            base: &base,
            docs: &self.docs,
            shipped: &folders,
            have: &have,
            lead: lead.as_deref(),
        });
        have.extend(got.iter().map(|one| one.name.clone()));
        let (more, by_hand) = snippets::find(
            &Ask {
                base: &base,
                docs: &self.docs,
                shipped: &folders,
                have: &have,
                lead: lead.as_deref(),
            },
            &shipped.exports,
        );
        lost.extend(by_hand);
        for one in more {
            let is_new = !got.iter().any(|other| other.of == one.of);
            if is_new && piece(&one.of).is_some() {
                got.push(one);
            }
        }
        for one in got {
            let why = format!("a copy of Herdr's {} with {}", one.of, one.by);
            let from = Taken {
                needed: Some(&why),
                root: Some(&shipped.folder),
                ..Taken::default()
            };
            self.take(&one.name, &shipped.folder.join(&one.of), from)?;
            let is_script = |file: &String| file.ends_with(".js") || file.ends_with(".mjs");
            let scripts = one.files.iter().filter(|(file, _)| is_script(file));
            let scripts: Vec<&str> = scripts.map(|(_, text)| text.as_str()).collect();
            if scripts.iter().any(|text| !text.is_empty()) {
                self.scripts.insert(one.name.clone(), scripts.join("\n"));
            }
            if let Some(folder) = self.plan.mods.get_mut(&one.name) {
                let files = one.files.into_iter();
                folder.extra = files
                    .map(|(file, text)| (file, Source::Text(text)))
                    .collect();
                folder.copy_of = Some(one.of);
                folder.hash = hash_with(&folder.hash, &folder.extra)?;
            }
        }
        let notes = lost.into_iter();
        self.plan
            .notes
            .extend(notes.map(|(what, why)| format!("{what}: left out, {why}")));
        Ok(())
    }

    fn note_needed(&mut self) {
        let mut groups: IndexMap<(&str, &str, &str), Vec<&str>> = IndexMap::new();
        for (name, folder) in &self.plan.mods {
            let Some(why) = &folder.needed else {
                continue;
            };
            let repository = folder.repository.as_deref().unwrap_or_default();
            let commit = head(folder.commit.as_deref().unwrap_or_default(), 12);
            let group = groups.entry((repository, commit, why)).or_default();
            group.push(name);
        }
        let groups: Vec<String> = groups
            .into_iter()
            .map(|((repository, commit, why), names)| {
                let mut from = String::new();
                if !repository.is_empty() {
                    from = format!(", {repository}");
                }
                if !commit.is_empty() {
                    from = format!("{from} at {commit}");
                }
                format!("{} ({why}{from})", names.join(", "))
            })
            .collect();
        let mut notes = Vec::new();
        if !groups.is_empty() {
            notes.push(format!("also needs {}", groups.join("; ")));
        }
        let mut told = BTreeSet::new();
        for one in self.plan.fetch.iter().filter(|one| one.is_companion) {
            if !told.insert((&one.repository, &one.reference, &one.why)) {
                continue;
            }
            let at = one.reference.as_ref().map(|at| format!(" at {at}"));
            let fetch = self.plan.fetch.iter();
            let names = fetch.filter(|other| other.repository == one.repository);
            let names: Vec<&str> = names.map(|other| other.name.as_str()).collect();
            notes.push(format!(
                "to fetch first: {}{}, {}, for {}",
                one.repository,
                at.unwrap_or_default(),
                one.why,
                names.join(", ")
            ));
        }
        self.plan.notes.extend(notes);
    }

    /// Takes blocks out of the layouts that show a mod nobody has, or puts Herdr's
    /// own piece there.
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
                let (pruned, stood) = prune(layout, &gone, &self.planner.shipped.main);
                let notes = notes_of_gone(&name, &gone, &stood, lost);
                self.plan.notes.extend(notes);
                self.plan.layouts.insert(name.clone(), pruned);
            }
            let mut args = Dict::new();
            args.insert("name".to_owned(), name.as_str().into());
            let is_ready = self.entry.kind == Kind::Mod;
            self.plan.ways.push(Way {
                rule: "layout",
                score: if is_ready { 110.0 } else { 0.0 },
                open: Some("layout.switch".to_owned()),
                args,
                ..Way::default()
            });
        }
    }

    /// Takes the files that the mods import and their folders lack.
    fn borrow(&mut self) -> Result<()> {
        let names: Vec<String> = self.plan.mods.keys().cloned().collect();
        for name in names {
            let Some(of) = self.plan.mods.get(&name) else {
                continue;
            };
            let files = of.files.files().iter().filter_map(|file| {
                let below = file.below.to_str()?.to_owned();
                Some((below, Source::File(file.path.clone())))
            });
            let mut files: Files = files.collect();
            files.extend(of.extra.clone());
            let (folder, root) = (of.folder.clone(), of.root.clone());
            let completed = complete(
                &borrow::Ask {
                    name: &name,
                    folder: &folder,
                    root: &root,
                    base: &self.plan.base,
                    docs: &self.docs,
                    shipped: &self.planner.shipped.folder,
                },
                files,
            );
            if !completed.added.is_empty() {
                let mut places: Vec<&str> = Vec::new();
                for (_, _, place) in &completed.added {
                    let folder = place
                        .rsplit_once('/')
                        .map_or(place.as_str(), |(folder, _)| folder);
                    if !places.contains(&folder) {
                        places.push(folder);
                    }
                }
                let note = format!(
                    "{name}: files its install step puts there were taken from {}",
                    places.join(", ")
                );
                self.plan.notes.push(head(&note, 400).to_owned());
            }
            for (_, path, _) in &completed.added {
                let bytes = std::fs::metadata(path).map_or(0, |about| about.len());
                self.room.take_bytes(path, bytes)?;
            }
            let missing = completed.missing.iter();
            let missing = missing.map(|(file, why)| format!("{name} imports {file}, {why}"));
            self.plan.notes.extend(missing);
            if let Some(of) = self.plan.mods.get_mut(&name) {
                let lacks = completed.missing.keys();
                let inside = lacks.filter(|file| !file.starts_with("../"));
                of.lacks = inside.cloned().collect();
            }
            if let Some(of) = self.plan.mods.get_mut(&name)
                && !completed.added.is_empty()
            {
                let added = completed.added.into_iter();
                of.extra
                    .extend(added.map(|(file, path, _)| (file, Source::File(path))));
                of.hash = hash_with(&of.hash, &of.extra)?;
            }
            for (path, file) in completed.beside {
                self.take_beside(&folder, &root, &path, file)?;
            }
        }
        Ok(())
    }

    /// A file beside the folders of the mods, or a folder there that only holds what
    /// they share.
    fn take_beside(&mut self, folder: &Path, root: &Path, path: &str, file: PathBuf) -> Result<()> {
        let Some((name, _)) = path.split_once('/') else {
            if !self.is_shipped(path) {
                let bytes = std::fs::metadata(&file).map_or(0, |about| about.len());
                self.room.take_bytes(&file, bytes)?;
                self.plan.beside.insert(path.to_owned(), file);
            }
            return Ok(());
        };
        if self.plan.mods.contains_key(name) || self.is_shipped(name) {
            return Ok(());
        }
        let shared = folder.parent().unwrap_or(root).join(name);
        let from = Taken {
            needed: Some("files that the mods beside it share"),
            root: Some(root),
            ..Taken::default()
        };
        self.take(name, &shared, from)?;
        if let Some(of) = self.plan.mods.get_mut(name) {
            (of.is_fixed, of.is_files_only) = (true, true);
        }
        Ok(())
    }
}

fn layout_name(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or_default();
    name.strip_suffix(".json").unwrap_or(name).to_owned()
}

/// The hash of a folder with these files over its own.
fn hash_with(folder: &str, extra: &Files) -> Result<String> {
    let mut hash = Sha256::new();
    hash.update(folder);
    for (file, source) in extra {
        hash.update((file.len() as u64).to_le_bytes());
        hash.update(file);
        hash.update(source.hash()?);
    }
    Ok(hex(&hash.finalize()))
}

/// What the person is told about the mods a layout has to do without.
fn notes_of_gone(
    layout: &str,
    gone: &BTreeSet<String>,
    stood: &Stood,
    lost: &BTreeMap<String, String>,
) -> Vec<String> {
    let why = |names: &[&String]| {
        let all: Vec<String> = names
            .iter()
            .map(|name| {
                let why = lost.get(*name).map_or("not found", String::as_str);
                format!("{name}: {why}")
            })
            .collect();
        head(&all.join("; "), 600).to_owned()
    };
    let mut notes = Vec::new();
    if !stood.is_empty() {
        let pieces: Vec<String> = stood
            .iter()
            .map(|(piece, name)| format!("{piece} instead of {name}"))
            .collect();
        let mut names: Vec<&String> = Vec::new();
        for name in stood.values() {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        notes.push(format!(
            "layout {layout}: Herdr's own {} ({})",
            pieces.join(", "),
            why(&names)
        ));
    }
    let left: Vec<&String> = gone
        .iter()
        .filter(|name| !stood.values().any(|stood| stood == *name))
        .collect();
    if !left.is_empty() {
        let names: Vec<&str> = left.iter().map(|name| name.as_str()).collect();
        notes.push(format!(
            "layout {layout} needs {}: left out ({})",
            names.join(", "),
            why(&left)
        ));
    }
    notes
}
