//! Putting what a version of an entry brings into the person's folders, in the place of
//! what the entry has there, as far as the person allowed it.

use std::{collections::BTreeSet, fs, os::unix::fs::PermissionsExt, path::Path};

use yebisu_gallery::{
    remove,
    setup::{Place, Work, settings::app_home::is_document},
    tree::{Room, Tree},
};

use super::{
    card::{Offer, Placed, joined, own_copy, replaced},
    entry::Look,
    in_app::{MOST_COPIED, MOST_FILES, is_data},
    journal::{Journal, text_there},
    made::{APP, is_kept_there, is_shared, leads_to_entry, wanted_in_bin},
    merge::merged,
    setup::{AT_LOGIN, Back, Done, SEEDS, Setups, program_apart, take_back},
    started,
    without::Without,
};
use crate::Result;

/// One version on its way in.
struct Version<'a> {
    look: &'a Look,
    /// The folder with everything of it.
    built: &'a Path,
}

impl Setups {
    /// Takes back what the entry has in the person's folders and puts what this version
    /// brings there. Returns what the person should know, when all of that is over.
    pub fn exchange(
        &self,
        key: &str,
        look: &Look,
        allowed: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        let folder = self.folder(key);
        let back = match folder.exists() {
            true => take_back(&folder)?,
            false => Back::default(),
        };
        let notes = self.apply(key, look, allowed)?;
        let journal = Journal::open(&folder)?;
        let mut all = back.told(&|path| journal.puts().any(|put| put == path));
        all.extend(notes);
        Ok(all)
    }

    fn apply(&self, key: &str, look: &Look, allowed: &BTreeSet<String>) -> Result<Vec<String>> {
        if look.setup.steps.is_empty() {
            return Ok(Vec::new());
        }
        let (folder, built) = (self.folder(key), self.built(key, look));
        fs::create_dir_all(&built)?;
        let pending = self.pending(key, look)?;
        let person = Without::new(&folder);
        let mut placed = Placed {
            content: look.hash.clone(),
            ..Placed::default()
        };
        let mut journal = Journal::open(&folder)?;
        let version = Version {
            look,
            built: &built,
        };
        let mut notes = Vec::new();
        for (at, step) in look.setup.steps.iter().enumerate() {
            let waits = pending.iter().find(|one| one.step == Some(at));
            if let Some(one) = waits.filter(|one| !allowed.contains(&one.id)) {
                // The card showed all of them, so this one is new since.
                notes.push(format!(
                    "{} changed after you allowed what the entry does to it, so it stays as it is. \
                     Installing the entry again asks for it.",
                    one.path.display()
                ));
                continue;
            }
            if let Offer::Stays(why) = self.offer(&person, key, look, &step.work) {
                let file = match &step.work {
                    Work::Copy { to, .. } => to.shown(),
                    _ => step.title.clone(),
                };
                notes.push(format!("{file}: {why}, so it stays as it is."));
                continue;
            }
            let put = match &step.work {
                Work::Run { .. } => continue,
                Work::Copy { from, to } => self.copy(&mut journal, &version, from, to, &mut notes),
                Work::Setting(setting) => {
                    let path = self.places.home.join(setting.agent.file());
                    let value = self.filled(setting, look);
                    journal.settle(&path, setting.kind, &value).map(drop)
                }
            };
            match put {
                Ok(()) => drop(placed.steps.insert(at)),
                Err(error) => notes.push(format!("{}: {error}", step.title)),
            }
        }
        let done = self.done(key, look);
        if done.has_run() {
            let scripts = pending.iter().filter(|one| one.step.is_none());
            let scripts = scripts.filter(|one| allowed.contains(&one.id));
            let allowed = scripts.map(|one| one.path.as_path()).collect();
            notes.extend(self.put_made(&mut journal, &version, &done, &allowed)?);
            let failed = look.setup.steps.iter().zip(&done.outcomes);
            let failed = failed.filter(|(_, outcome)| !outcome.is_ok);
            notes.extend(failed.map(|(step, outcome)| {
                let log = built.join("log.txt");
                format!(
                    "{} did not work. {} All it said is in {}.",
                    step.title,
                    outcome.text,
                    log.display()
                )
            }));
        }
        placed.write(&folder)?;
        Ok(notes)
    }

    fn copy(
        &self,
        journal: &mut Journal,
        version: &Version<'_>,
        from: &Place,
        to: &Place,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        let Some((from, path)) = self.source(version.look, from).zip(self.target(to)) else {
            return Ok(());
        };
        if !from.path.is_dir() {
            if let Some(program) = program_apart(version.built, &from.path, to) {
                let led = self.led(&from.path, to);
                keep_program(&from.path, led, &program)?;
            }
            let written = self.written(version.built, &from.path, to);
            let file = version
                .built
                .join("new")
                .join(to.shown().trim_start_matches("~/"));
            if path.symlink_metadata().is_err() {
                return journal
                    .put(&path, &written.file(file)?, None, None)
                    .map(drop);
            }
            // As it was offered: another text there by now is refused.
            let Ok(Some((old, new))) = replaced(&Without::nothing(), &written, &path) else {
                return Ok(());
            };
            if let Some(new) = joined(to, &old, &new) {
                yebisu_gallery::write(&file, new.as_bytes())?;
                let script = Some([old.as_str(), new.as_str()]);
                return journal.put(&path, &file, Some(&old), script).map(drop);
            }
            let file = written.file(file)?;
            return journal.put(&path, &file, Some(&old), None).map(drop);
        }
        // A folder is kept in the entry's own one.
        let (Place::Home(below) | Place::App(below)) = to else {
            return Ok(());
        };
        let below = below.trim_end_matches('/');
        let Some(own) = own_copy(version.built, to) else {
            return Ok(());
        };
        remove(&own)?;
        // The same list that the card goes by. Files that links lead to come in their
        // place, or a link would lead somewhere else from here.
        let tree = Tree::list(&from.path, from.root, &mut Room::default())?;
        tree.copy(&own)?;
        for file in tree.files().iter().filter(|file| !is_document(&file.below)) {
            if let Some(text) = self.led(&file.path, to) {
                fs::write(own.join(&file.below), text)?;
            }
        }
        self.spread(journal, &own, &path, below, notes)
    }

    /// Links a folder of the entry, or what is in it where others put things too.
    fn spread(
        &self,
        journal: &mut Journal,
        own: &Path,
        to: &Path,
        below: &str,
        notes: &mut Vec<String>,
    ) -> Result<()> {
        let is_new = to.symlink_metadata().is_err();
        let in_app = to.starts_with(&self.places.app);
        // Who uses the files writes to them.
        let is_written = in_app || is_kept_there(below);
        let is_open = match is_new {
            // In Herdr's folder those at the top are for everybody.
            true if in_app => to.parent() == Some(&self.places.app) || is_data(below),
            true => is_shared(below) || is_written && is_small(own),
            false => to.is_dir() && !leads_to_entry(to, &self.places.setups()),
        };
        if own.is_file() && is_new && is_written && is_small(own) {
            return journal.put(to, own, None, None).map(drop);
        }
        if !is_open || own.is_symlink() || !own.is_dir() {
            return link(journal, to, own, notes);
        }
        let mut names: Vec<_> = fs::read_dir(own)?
            .flatten()
            .map(|one| one.file_name())
            .collect();
        names.sort();
        for name in names {
            let below = format!("{below}/{}", name.to_string_lossy());
            self.spread(journal, &own.join(&name), &to.join(&name), &below, notes)?;
        }
        Ok(())
    }

    fn put_made(
        &self,
        journal: &mut Journal,
        version: &Version<'_>,
        done: &Done,
        allowed: &BTreeSet<&Path>,
    ) -> Result<Vec<String>> {
        let built = version.built;
        let mut notes = Vec::new();
        let wanted = wanted_in_bin(version.look, built, done.programs.keys());
        for (name, path) in &done.programs {
            link(
                journal,
                &self.places.programs().join(name),
                path,
                &mut notes,
            )?;
            let is_apart = done.apart.contains(name);
            if is_apart || wanted.contains(name.as_str()) {
                let to = self.places.home.join(".local/bin").join(name);
                let starter = built.join("bin").join(name);
                let from = match is_apart {
                    true => &starter,
                    false => path,
                };
                if is_apart {
                    write_program(&starter, &started::starter(&self.places, path))?;
                }
                link(journal, &to, from, &mut notes)?;
            }
        }
        for left in &done.left {
            let (from, to) = (
                built.join("home").join(&left.path),
                self.places.real(&left.path),
            );
            if !left.is_change {
                let fresh = built.join("new").join(&left.path);
                self.put_left(journal, &left.path, (&from, &to, &fresh), &mut notes)?;
                continue;
            }
            let change = match self.changed(&Without::nothing(), built, &left.path) {
                Ok(change) => change,
                Err(why) => {
                    let to = to.display();
                    notes.push(format!(
                        "{to} stays as it is, whatever a script made of it: {why}."
                    ));
                    continue;
                }
            };
            let text = |of: &str| text_there(&built.join(of).join(&left.path));
            let (seen, made, now) = (text("seen")?, text("home")?, text_there(&to)?);
            let (old, new) = match change {
                Some(change) if allowed.contains(to.as_path()) => (change.old, change.new),
                Some(_) => continue,
                // It has that already, maybe from another entry, which can go.
                None => (now.clone().unwrap_or_default(), now.unwrap_or_default()),
            };
            let file = built.join("new").join(&left.path);
            yebisu_gallery::write(&file, new.as_bytes())?;
            let script = [seen.unwrap_or_default(), made.unwrap_or_default()];
            let script = script.each_ref().map(String::as_str);
            journal.put(&to, &file, Some(&old), Some(script))?;
        }
        notes.extend(done.not_taken.iter().map(|what| {
            format!("What a script of it made in Herdr's folder is not taken over: {what}.")
        }));
        if done.is_more {
            let home = built.join("home");
            notes.push(format!(
                "A script made more for the home folder than is put there. The rest is in {}.",
                home.display()
            ));
        }
        Ok(notes)
    }
}

impl Setups {
    /// Something new that the steps left. The person, an agent and other installers add to
    /// some files, and Herdr, its mods and programs write where they keep their settings.
    /// So these are real files: what was added stays when the entry goes.
    fn put_left(
        &self,
        journal: &mut Journal,
        name: &str,
        (from, to, fresh): (&Path, &Path, &Path),
        notes: &mut Vec<String>,
    ) -> Result<()> {
        let in_app = name
            .strip_prefix(APP)
            .map(|rest| rest.trim_start_matches('/'));
        let is_settings = in_app.is_some_and(|rest| !rest.contains('/') && rest.ends_with(".json"));
        let is_shared = SEEDS.contains(&name) || AT_LOGIN.contains(&name) || is_settings;
        // Another step of the entry made the file just now.
        if is_shared
            && journal.puts().any(|put| put == to)
            && let (Ok(Some(text)), Ok(Some(now))) = (text_there(from), text_there(to))
            && let Ok(new) = merged("", &text, &now)
        {
            yebisu_gallery::write(fresh, new.as_deref().unwrap_or(&now).as_bytes())?;
            return journal
                .put(to, fresh, Some(&now), Some(["", &text]))
                .map(drop);
        }
        let is_written = in_app.is_some() || is_kept_there(name);
        let is_copied = is_written && from.is_file() && is_small(from);
        if to.symlink_metadata().is_err() && (is_shared || is_copied) {
            let text = text_there(from).ok().flatten().filter(|_| is_shared);
            if text.is_some() || is_copied {
                let script = text.as_deref().map(|text| ["", text]);
                return journal.put(to, from, None, script).map(drop);
            }
        }
        link(journal, to, from, notes)
    }
}

/// A file that is no burden to copy, or a folder with few files.
fn is_small(path: &Path) -> bool {
    let about = fs::metadata(path);
    about.is_ok_and(|about| match about.is_dir() {
        true => {
            let all = Tree::list(path, path, &mut Room::default());
            all.is_ok_and(|all| all.files().len() <= MOST_FILES)
        }
        false => about.len() <= MOST_COPIED,
    })
}

/// Keeps a program of an entry where one of ours starts it.
fn keep_program(from: &Path, led: Option<String>, to: &Path) -> Result<()> {
    match led {
        Some(text) => write_program(to, &text),
        None => {
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)?;
            }
            remove(to)?;
            fs::copy(from, to)?;
            Ok(fs::set_permissions(to, fs::Permissions::from_mode(0o755))?)
        }
    }
}

fn write_program(path: &Path, text: &str) -> Result<()> {
    yebisu_gallery::write(path, text.as_bytes())?;
    Ok(fs::set_permissions(
        path,
        fs::Permissions::from_mode(0o755),
    )?)
}

/// A link where nothing is; otherwise both are named.
fn link(journal: &mut Journal, at: &Path, to: &Path, notes: &mut Vec<String>) -> Result<()> {
    if !journal.link(at, to)? && !fs::read_link(at).is_ok_and(|now| now == to) {
        notes.push(format!(
            "{} was there already and stays as it is. The entry's is {}.",
            at.display(),
            to.display()
        ));
    }
    Ok(())
}
