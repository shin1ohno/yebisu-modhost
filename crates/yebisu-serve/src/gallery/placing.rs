//! Putting what a version of an entry brings into the person's folders, in the place of
//! what the entry has there, as far as the person allowed it.

use std::{collections::BTreeSet, fs, path::Path};

use yebisu_gallery::{
    remove,
    setup::{Place, Work},
    tree::{Room, Tree},
};

use super::{
    card::{Offer, Placed, own_copy, replaced},
    entry::Look,
    journal::{Journal, text_there},
    made::{is_shared, leads_to_entry, names_local_bin},
    setup::{AT_LOGIN, Back, Done, SEEDS, Setups, take_back},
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
            if let Offer::Stays(why) = self.offer(&person, &folder, look, &step.work) {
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
            if path.symlink_metadata().is_err() {
                return journal.put(&path, &from.path, None, None).map(drop);
            }
            // As it was offered: another text there by now is refused.
            return match replaced(&Without::nothing(), &from.path, &path) {
                Ok(Some((old, _))) => journal.put(&path, &from.path, Some(&old), None).map(drop),
                _ => Ok(()),
            };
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
        Tree::list(&from.path, from.root, &mut Room::default())?.copy(&own)?;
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
        let is_open = match is_new {
            true => is_shared(below),
            false => to.is_dir() && !leads_to_entry(to, &self.places.setups()),
        };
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
        let names_local = names_local_bin(version.look);
        for (name, path) in &done.programs {
            link(
                journal,
                &self.places.programs().join(name),
                path,
                &mut notes,
            )?;
            if names_local {
                let to = self.places.home.join(".local/bin").join(name);
                link(journal, &to, path, &mut notes)?;
            }
        }
        for left in &done.left {
            let (from, to) = (
                built.join("home").join(&left.path),
                self.places.home.join(&left.path),
            );
            if !left.is_change {
                // The person, an agent and other installers add to these, so they are real
                // files: what was added stays when the entry goes.
                let name = left.path.as_str();
                let is_shared = SEEDS.contains(&name) || AT_LOGIN.contains(&name);
                let text = text_there(&from).ok().flatten();
                match text.filter(|_| is_shared) {
                    Some(text) if to.symlink_metadata().is_err() => {
                        journal.put(&to, &from, None, Some(["", &text]))?;
                    }
                    _ => link(journal, &to, &from, &mut notes)?,
                }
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
