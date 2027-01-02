//! Bringing an entry in: for the first time, as an update, and again after it was stopped.
//! It is all or nothing. What can be checked is checked before the first step runs, the
//! new version is made ready beside the one that runs, and the state names that one until
//! everything of the new one is there. So whatever fails or is cut short, the next look at
//! the state brings back what was there, and where that cannot be, the person is told.

use std::{
    collections::BTreeSet,
    thread,
    time::{Duration, Instant},
};

use yebisu_gallery::{
    install::{Docking, Known, MOST_TRIES, Made, Record, Staged},
    state::{Installed, State as Decided},
};
use yebisu_scene_wire::GalleryAnswer;

use super::{
    coming::Ticket,
    entry::Look,
    started,
    work::{Gallery, Say, refused},
};
use crate::{Error, Result, window::State};

/// The app looks at its folders at least this often.
const SETTLE: Duration = Duration::from_secs(6);
pub(super) const WINDOW_TIME: Duration = Duration::from_secs(20);
/// How Herdr's words begin when it reads no key at all.
const KEYS_REFUSED: &str = "keys.json was not applied";
const NOT_DONE: &str = "What it needs before it opens was not done to the end. Installing it \
                        again does the rest.";

fn called_off() -> Error {
    refused("It was called off.")
}

/// An error in front of another sentence.
fn sentence(error: &Error) -> String {
    let text = error.to_string();
    match text.ends_with(['.', '!', '?', '…']) {
        true => text,
        false => text + ".",
    }
}

impl Gallery {
    /// Works out the names that the mods of an entry get here; `installed` has those that
    /// they have. An error where it cannot come in, because something else has its place.
    pub(super) fn name(&self, look: &mut Look, installed: Option<&Installed>) -> Result<()> {
        let made = self.made(look);
        let known = Known {
            names: installed.map(|one| &one.mods),
            made: made.as_ref(),
        };
        look.names = self.home.names(&look.plan, &self.reader.shipped, known)?;
        Ok(())
    }

    /// What its steps made, if it has any that can make something.
    fn made(&self, look: &Look) -> Option<Made> {
        let made = || self.setups.made(&look.entry.key, look);
        look.setup.has_commands().then(made)
    }

    /// What the person should know before anything else about an entry that is installed.
    pub(super) fn troubles(&self, look: &Look, installed: Option<&Installed>) -> Vec<String> {
        let Some(installed) = installed else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !installed.trouble.is_empty() {
            out.push(installed.trouble.clone());
        }
        let is_it = installed.hash == look.hash;
        if is_it && !self.setups.is_finished(&look.entry.key, look) {
            out.push(NOT_DONE.to_owned());
        }
        out
    }

    /// Installs or updates what the person approved, by its hash. Nothing of any
    /// other content gets near the app.
    pub(super) fn install(
        &self,
        key: &str,
        approved: Option<&str>,
        ticket: &Ticket,
        say: Say<'_>,
    ) -> Result<GalleryAnswer> {
        if ticket.is_called_off() {
            return Err(called_off());
        }
        let mut look = self.reader.look(self.reader.entry(key)?, None, say)?;
        if look.plan.mods.is_empty() && look.plan.layouts.is_empty() {
            return Err(refused(
                "This entry has no mod and no layout that can be installed.",
            ));
        }
        let decided = self.state.read()?;
        let before = decided.installed.get(key);
        let asked = self.name(&mut look, before);
        let asked = asked.and_then(|()| self.asked(&look, &decided));
        let asked = asked.map_err(|error| self.failed(key, &error))?;
        let is_approved = decided.approved.get(key) == Some(&look.hash);
        let is_yes = approved == Some(asked.hash.as_str());
        if !is_yes && !(is_approved && asked.changes.is_empty()) {
            return self.approval(&look, &decided, asked);
        }

        let is_update = before.is_some_and(|before| before.hash != look.hash);
        let cut = self.take_steps(&look, ticket, say).err();
        let put = match cut {
            _ if ticket.is_called_off() => Err(called_off()),
            // Nobody knows what is missing of it, and the other one is whole.
            Some(error) if is_update => Err(error),
            cut => {
                let put = self.put(&look, &asked.changes, ticket, say);
                put.map(|put| (put, cut))
            }
        };
        let put = put.map_err(|error| self.failed(key, &error));
        // The version that is not installed goes, whichever that is now.
        let installed = self.state.read()?.installed.remove(key);
        if let Err(error) = self.setups.tidy(key, installed.as_ref()) {
            self.log.say(format!("cannot tidy up after {key}: {error}"));
        }
        let ((is_loaded, decided, mut notes), cut) = put?;
        self.make_room(&decided, &look);
        if is_loaded {
            notes.append(&mut self.settle(key));
        } else {
            notes.push("It is installed, but stopped, so nothing of it runs.".to_owned());
        }
        notes.extend(cut.map(|error| {
            let error = sentence(&error);
            format!("What its steps make may be missing. {error}")
        }));
        // A file that changed meanwhile has its own note.
        let allowed = self.allowed(key, &decided);
        let pending = self.setups.pending(key, &look).unwrap_or_default();
        let mut scripts = pending.iter().filter(|one| one.is_of_script());
        if is_loaded && scripts.any(|one| !allowed.contains(&one.id)) {
            let more = "A script of it wants to change files of yours. Nothing was changed; \
                        its details show the difference, and installing it again asks for it.";
            notes.push(more.to_owned());
        }
        notes.append(&mut self.setups.told(key));
        self.done(key, notes)
    }

    /// Why something failed, and what is there now.
    fn failed(&self, key: &str, error: &Error) -> Error {
        let now = match self.restore(key) {
            Ok(false) => return Error::Refused(error.to_string()),
            Ok(true) => "What was installed before is there as it was.".to_owned(),
            Err(why) => format!(
                "What was installed before does not run now, because it could not be brought \
                 back: {why}"
            ),
        };
        Error::Refused(format!("{} {now}", sentence(error)))
    }

    /// Brings back what is installed, if something took it out on the way. Says whether
    /// anything is installed.
    fn restore(&self, key: &str) -> Result<bool> {
        let decided = self.state.read()?;
        let Some(before) = decided.installed.get(key) else {
            return Ok(false);
        };
        if !decided.stopped && !before.stopped && self.record(key)?.is_none() {
            self.bring_back(key, before, &|_| {})?;
        }
        Ok(true)
    }

    /// Runs what the entry needs. What fails of it is told later and holds nothing up. An
    /// error says that it was not taken to its end.
    fn take_steps(&self, look: &Look, ticket: &Ticket, say: Say<'_>) -> Result<()> {
        let key = &look.entry.key;
        let runner = &self.setups.runner;
        runner.begin(key);
        // Whoever stops or removes it writes that down and ends the steps then. So
        // either it is read here, or the steps have begun by then.
        let ran = self.state.read().map_err(Error::from).and_then(|decided| {
            let installed = decided.installed.get(key);
            let may_run = !ticket.is_called_off()
                && !decided.stopped
                && !installed.is_some_and(|one| one.stopped);
            match may_run {
                true => self.setups.run(key, look, say),
                false => Ok(()),
            }
        });
        let was_ended = runner.is_ended();
        runner.rest();
        if let Err(error) = ran {
            self.log
                .say(format!("the steps of {key} could not be taken: {error}"));
            let error = sentence(&error);
            return Err(Error::Refused(format!(
                "Its steps could not be taken to the end: {error}"
            )));
        }
        match was_ended {
            true => Err(refused("Its steps were ended before they were done.")),
            false => Ok(()),
        }
    }

    /// Lets it take the place of what is installed. Returns whether it runs, what is
    /// decided then, and what the person should know.
    fn put(
        &self,
        look: &Look,
        changes: &BTreeSet<String>,
        ticket: &Ticket,
        say: Say<'_>,
    ) -> Result<(bool, Decided, Vec<String>)> {
        let key = &look.entry.key;
        say("Installing");
        let may_run = |decided: &Decided| {
            if ticket.is_called_off() {
                return Err(called_off());
            }
            let before = decided.installed.get(key);
            Ok(!decided.stopped && !before.is_some_and(|before| before.stopped))
        };
        // Only this makes it the version that is installed and approved.
        let decide = |decided: &mut Decided| {
            let mut installed = Installed::new(&look.entry, look.hash.clone(), look.others.clone());
            installed.mods = look.names.clone();
            let before = decided.installed.get(key);
            installed.stopped = before.is_some_and(|before| before.stopped);
            decided.installed.insert(key.clone(), installed);
            decided.approved.insert(key.clone(), look.hash.clone());
            if !changes.is_empty() {
                let all = decided.changes.entry(key.clone()).or_default();
                all.extend(changes.iter().cloned());
            }
        };
        self.bring_in(look, changes, &may_run, &decide)
    }

    /// Writes the entry into the app home if it may run, and then decides the rest of
    /// what changes, all while the hands are held. What takes long comes before:
    /// whoever stops code waits for a few names to change and for nothing else.
    fn bring_in(
        &self,
        look: &Look,
        changes: &BTreeSet<String>,
        may_run: &dyn Fn(&Decided) -> Result<bool>,
        decide: &dyn Fn(&mut Decided),
    ) -> Result<(bool, Decided, Vec<String>)> {
        for _ in 0..MOST_TRIES {
            let ready = match may_run(&self.state.read()?)? {
                true => Some(self.stage(look)?),
                false => None,
            };
            let _hands = self.hands();
            let is_wanted = may_run(&self.state.read()?)?;
            let put = match &ready {
                Some(ready) if is_wanted => self.write(look, ready, changes, decide)?,
                // It was started meanwhile.
                None if is_wanted => None,
                _ => Some((self.state.change(decide)?, Vec::new())),
            };
            if let Some((decided, notes)) = put {
                return Ok((is_wanted, decided, notes));
            }
        }
        Err(yebisu_gallery::Error::Restless.into())
    }

    /// Makes its files ready beside those of the app.
    fn stage(&self, look: &Look) -> Result<Staged> {
        let made = self.made(look);
        let known = Known {
            names: Some(&look.names),
            made: made.as_ref(),
        };
        let shipped = &self.reader.shipped;
        let ready = self
            .home
            .stage(&look.plan, shipped, Docking::Never, known)?;
        // They stand in what the person read, and in what goes into their folders.
        let is_other = |(name, here): (&String, &String)| {
            let one = ready.record().mods.get(name);
            one.is_some_and(|one| one.to != *here)
        };
        if look.names.iter().any(is_other) {
            return Err(refused(
                "Something else took the name of one of its mods meanwhile.",
            ));
        }
        ready.write_others(&|path| started::in_a_mod(&self.places, path))?;
        Ok(ready)
    }

    /// Puts what was made ready into the app home and the person's folders, and writes
    /// down that it is there; nothing if the app home changed meanwhile, and if any of it
    /// fails, nothing of the entry stays in either place.
    /// Code that runs already is ended first, so that old and new never run side by
    /// side. Returns what the person should know too.
    fn write(
        &self,
        look: &Look,
        ready: &Staged,
        changes: &BTreeSet<String>,
        decide: &dyn Fn(&mut Decided),
    ) -> Result<Option<(Decided, Vec<String>)>> {
        let key = &look.entry.key;
        let put = || -> Result<Option<(Decided, Vec<String>)>> {
            self.remember(std::slice::from_ref(key))?;
            if self.home.put(ready)?.is_none() {
                return Ok(None);
            }
            let mut allowed = self.allowed(key, &self.state.read()?);
            allowed.extend(changes.iter().cloned());
            let notes = self.setups.exchange(key, look, &allowed)?;
            let decided = self.state.change(decide)?;
            // If this fails, the next start only does all of it once more.
            if let Err(error) = self.home.finish(key) {
                self.log.say(format!("cannot finish {key}: {error}"));
            }
            Ok(Some((decided, notes)))
        };
        let write = || {
            let put = put();
            if put.is_err() {
                let out = self.home.remove(key).map_err(Error::from);
                let out = out.and_then(|_| self.setups.undo(key));
                for note in out.unwrap_or_else(|error| vec![error.to_string()]) {
                    self.log.say(format!("after a failure of {key}: {note}"));
                }
            }
            put
        };
        let has_old = self.home.records()?.contains_key(key);
        // Python packages are found through a variable of the window, and it writes down
        // what its mods share from what it has in memory.
        if has_old || self.setups.has_python(key, look) || self.setups.has_shared(key, look) {
            self.window.hold(write)
        } else {
            write()
        }
    }

    /// Installs again what was installed. If that cannot be, it is written down, and the
    /// person reads it wherever the entry is shown.
    pub(super) fn bring_back(&self, key: &str, installed: &Installed, say: Say<'_>) -> Result<()> {
        let Err(error) = self.put_back(key, installed, say) else {
            return Ok(());
        };
        self.log.say(format!("cannot bring back {key}: {error}"));
        let trouble = format!(
            "It does not run now, because it could not be brought back: {} Starting it tries \
             that again.",
            sentence(&error)
        );
        let _hands = self.hands();
        self.state.change(|decided| {
            let is_stopped = decided.stopped;
            let one = decided.installed.get_mut(key);
            if let Some(one) = one.filter(|one| !is_stopped && !one.stopped) {
                one.trouble = trouble;
            }
        })?;
        Err(error)
    }

    /// From the same commits.
    fn put_back(&self, key: &str, installed: &Installed, say: Say<'_>) -> Result<()> {
        let look = self.look_again(key, installed, say)?;
        if look.hash != installed.hash {
            return Err(refused(
                "Its files would be installed in another way than you approved.",
            ));
        }
        let may_run = |decided: &Decided| {
            let now = decided.installed.get(key);
            let may_run = !decided.stopped && decided.approved.get(key) == Some(&look.hash);
            if !may_run || now.is_none_or(|now| now.stopped) {
                return Err(refused("It was stopped or removed meanwhile."));
            }
            Ok(true)
        };
        let decide = |decided: &mut Decided| runs_again(decided, key, &look);
        let put = self.bring_in(&look, &BTreeSet::new(), &may_run, &decide)?;
        for note in put.2 {
            self.log.say(note);
        }
        Ok(())
    }

    fn look_again(&self, key: &str, installed: &Installed, say: Say<'_>) -> Result<Look> {
        let entry = installed.listed(key);
        let mut look = self.reader.look(entry, Some(&installed.others), say)?;
        self.name(&mut look, Some(installed))?;
        Ok(look)
    }

    pub(super) fn start(&self, key: &str, say: Say<'_>) -> Result<GalleryAnswer> {
        let decided = self.state.read()?;
        let installed = decided
            .installed
            .get(key)
            .ok_or_else(|| refused("It is not installed."))?;
        if self.record(key)?.is_some() {
            return self.done(key, Vec::new());
        }
        let look = self.look_again(key, installed, say)?;
        if decided.approved.get(key) != Some(&look.hash) {
            let asked = self.asked(&look, &decided)?;
            return self.approval(&look, &decided, asked);
        }
        say("Starting");
        let may_run = |decided: &Decided| {
            let is_installed = decided.installed.contains_key(key);
            if !is_installed || decided.approved.get(key) != Some(&look.hash) {
                return Err(refused("It was removed meanwhile."));
            }
            Ok(!decided.stopped)
        };
        // Last, so that it stays stopped if its files cannot be written.
        let decide = |decided: &mut Decided| runs_again(decided, key, &look);
        let (is_loaded, _, mut notes) =
            self.bring_in(&look, &BTreeSet::new(), &may_run, &decide)?;
        if is_loaded {
            notes.append(&mut self.settle(key));
        } else {
            notes.push("The whole gallery is stopped, so nothing of it runs yet.".to_owned());
        }
        if !self.setups.is_finished(key, &look) {
            notes.push(NOT_DONE.to_owned());
        }
        self.done(key, notes)
    }

    /// Waits until the app has read the new files, and returns what it says about
    /// them.
    fn settle(&self, key: &str) -> Vec<String> {
        let Ok(Some(record)) = self.record(key) else {
            return Vec::new();
        };
        let is_ready = |state: &State| !matches!(state, State::Changing | State::Down);
        if !matches!(self.window.wait(WINDOW_TIME, is_ready), State::Ready(_)) {
            return Vec::new();
        }
        let mut notes = Vec::new();
        let mut has_keys = !record.keys.is_empty();
        let start = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(300));
            let Ok(shown) = self.window.herdr.shown() else {
                if start.elapsed() > SETTLE {
                    return notes;
                }
                continue;
            };
            let mut errors = shown.errors.iter();
            if has_keys && errors.any(|error| error.starts_with(KEYS_REFUSED)) {
                // One key that Herdr cannot read, and no key works at all.
                has_keys = false;
                let _hands = self.hands();
                notes.push(match self.home.drop_keys(key) {
                    Ok(()) => "Herdr refused its keys, so they were left out.".to_owned(),
                    Err(error) => error.to_string(),
                });
            }
            let mut errors = errors_of(&record, &shown);
            // An error can be about a file that was not there a moment ago.
            if errors.is_empty() || start.elapsed() > SETTLE {
                notes.append(&mut errors);
                return notes;
            }
        }
    }
}

/// An entry that is there again, as it was.
fn runs_again(decided: &mut Decided, key: &str, look: &Look) {
    if let Some(one) = decided.installed.get_mut(key) {
        one.stopped = false;
        one.trouble.clear();
        one.mods.clone_from(&look.names);
    }
}

/// What Herdr says about the mods and layouts of an entry.
pub(super) fn errors_of(record: &Record, shown: &crate::herdr::Shown) -> Vec<String> {
    let mods = record.mods.values();
    let mods = mods.map(|one| format!("mod {}:", one.to));
    let layouts = record.layouts.values();
    let layouts = layouts.map(|name| format!("layouts/{name}.json was not applied"));
    let starts: Vec<String> = mods.chain(layouts).collect();
    let errors = shown.errors.iter();
    errors
        .filter(|error| starts.iter().any(|start| error.starts_with(start)))
        .cloned()
        .collect()
}
