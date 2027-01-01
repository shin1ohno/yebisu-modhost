//! What the person asks of the gallery. The state file is changed so that a crash
//! never leaves code running that was not approved, or was stopped or removed.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use serde_json::Map;
use yebisu_gallery::{
    index::{Listed, Listing, Query},
    install::{Docking, Home, MOST_TRIES, Opener, Record, Records, SHIPPED_LAYOUTS, Staged},
    place::Kind,
    state::{Installed, State as Decided, StateFile},
};
use yebisu_scene_wire::{
    GalleryAnswer, GalleryAsk, GalleryItem, GalleryKind, GalleryStep, GalleryStepState,
    limits::MAX_GALLERY_PAGE,
};

use super::{
    card,
    coming::{Coming, Ticket},
    entry::{Look, Reader},
    item_of, pictures,
    refresh::{self, Tries},
    setup::Setups,
    words,
};
use crate::{
    Error, Result,
    herdr::Shown,
    log::Log,
    places::Places,
    window::{State, Window},
};

/// The app looks at its folders at least this often.
const SETTLE: Duration = Duration::from_secs(6);
const WINDOW_TIME: Duration = Duration::from_secs(20);
/// How Herdr's words begin when it reads no key at all.
const KEYS_REFUSED: &str = "keys.json was not applied";
/// For leading the window away from what ends. It ends all the same.
const LEAVE_TIME: Duration = Duration::from_secs(10);
/// Dialogs of one entry that lie above each other.
const MOST_DIALOGS: usize = 6;

type Say<'a> = &'a dyn Fn(&str);

pub struct Gallery {
    places: Places,
    reader: Reader,
    state: StateFile,
    home: Home,
    window: Window,
    log: Arc<Log>,
    setups: Setups,
    pub coming: Coming,
    /// Held while the state and the app home change, and never while something
    /// is fetched or read: what stops code must not wait for that. Whoever takes
    /// it looks at the state again.
    hands: Mutex<()>,
}

/// What is known about all entries at one moment.
struct Now {
    decided: Decided,
    records: Records,
    shown: Shown,
    tries: Tries,
    listing: Arc<Listing>,
}

fn refused(text: &str) -> Error {
    Error::Refused(text.to_owned())
}

/// Whether the window shows something of the entry.
fn is_shown(record: &Record, shown: &Shown) -> bool {
    record.layouts.values().any(|name| *name == shown.layout)
        || record
            .mods
            .values()
            .any(|one| shown.overlays.contains(&one.to))
}

impl Gallery {
    pub fn new(
        places: &Places,
        reader: Reader,
        window: Window,
        log: Arc<Log>,
        setups: Setups,
    ) -> Self {
        Self {
            state: StateFile::new(places.gallery_state()),
            home: Home::new(&places.app),
            places: places.clone(),
            reader,
            window,
            log,
            setups,
            coming: Coming::default(),
            hands: Mutex::default(),
        }
    }

    fn hands(&self) -> MutexGuard<'_, ()> {
        self.hands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Without the gallery only Herdr's own mods run, with it those that were
    /// there before too.
    fn sort_others(&self, is_stopped: bool) -> Result<()> {
        if !is_stopped {
            return Ok(self.home.bring_back(&self.reader.shipped)?);
        }
        let others = self.home.set_aside(&self.reader.shipped)?;
        if !others.is_empty() {
            let others = others.join(", ");
            self.log
                .say(format!("put aside while the gallery is stopped: {others}"));
        }
        Ok(())
    }

    /// Brings the app home in line with what was decided. Call it before the
    /// window starts.
    pub fn repair(&self) -> Result<()> {
        for id in self.home.repair()? {
            self.log
                .say(format!("undid an installation cut short: {id}"));
        }
        let decided = self.state.read()?;
        let may_run = |key: &String| {
            let installed = decided.installed.get(key);
            !decided.stopped
                && installed
                    .is_some_and(|one| !one.stopped && decided.approved.get(key) == Some(&one.hash))
        };
        let records = self.home.records()?;
        for key in records.keys().filter(|key| !may_run(key)) {
            self.log.say(format!("took out what may not run: {key}"));
            self.home.remove(key)?;
        }
        let keys: Vec<String> = decided.installed.keys().cloned().collect();
        let is_loaded = |key: &str| {
            let key = key.to_owned();
            records.contains_key(&key) && may_run(&key)
        };
        for note in self.setups.undo_others(&is_loaded, &keys)? {
            self.log.say(note);
        }
        self.sort_others(decided.stopped)?;
        for (key, installed) in &decided.installed {
            if may_run(key)
                && !records.contains_key(key)
                && let Err(error) = self.put_back(key, installed, &|_| {})
            {
                self.log.say(format!("cannot install {key} again: {error}"));
            }
        }
        Ok(())
    }

    pub fn answer(&self, ask: GalleryAsk, ticket: &Ticket, say: Say<'_>) -> Result<GalleryAnswer> {
        match ask {
            GalleryAsk::List {
                kind,
                query,
                installed,
                offset,
                limit,
            } => {
                let query = Query {
                    kind: kind.map(|kind| match kind {
                        GalleryKind::Mod => Kind::Mod,
                        GalleryKind::Layout => Kind::Layout,
                    }),
                    words: query,
                };
                self.list(&query, installed, offset, limit)
            }
            GalleryAsk::Details { key } => self.details(&key, say),
            GalleryAsk::Install { key } => self.install(&key, None, ticket, say),
            GalleryAsk::Approve { key, hash } => self.install(&key, Some(hash), ticket, say),
            GalleryAsk::Open { key, way } => self.open(&key, way.into()),
            GalleryAsk::Close { key } => self.close(&key),
            GalleryAsk::Remove { key } => self.remove(&key, say),
            GalleryAsk::Stop { key: Some(key) } => self.stop(&key, say),
            GalleryAsk::Stop { key: None } => self.stop_all(say),
            GalleryAsk::Start { key: Some(key) } => self.start(&key, say),
            GalleryAsk::Start { key: None } => self.start_all(say),
            GalleryAsk::Unknown => Err(refused("This host does not know this request.")),
        }
    }

    fn now(&self, listing: Arc<Listing>) -> Result<Now> {
        Ok(Now {
            decided: self.state.read()?,
            records: self.home.records()?,
            // Without a window nothing is open.
            shown: self.window.herdr.shown().unwrap_or_default(),
            tries: refresh::read(&self.places),
            listing,
        })
    }

    fn list(
        &self,
        query: &Query,
        is_installed: bool,
        offset: u32,
        limit: u16,
    ) -> Result<GalleryAnswer> {
        let listing = self.reader.listing();
        // What is installed can be told without the index.
        let listing = if is_installed {
            listing.unwrap_or_default()
        } else {
            listing?
        };
        let now = self.now(listing.clone())?;
        let installed = Listing {
            entries: now
                .decided
                .installed
                .iter()
                .map(|(key, one)| {
                    listing
                        .find(key)
                        .cloned()
                        .unwrap_or_else(|| one.listed(key))
                })
                .collect(),
            ..Listing::default()
        };
        let from = if is_installed { &installed } else { &*listing };
        let found = from.search(query);
        let page = found
            .iter()
            .skip(offset as usize)
            .take(limit.min(MAX_GALLERY_PAGE).into());
        Ok(GalleryAnswer::List {
            total: u32::try_from(found.len()).unwrap_or(u32::MAX),
            offset,
            items: page.map(|entry| item(entry, &now)).collect(),
            stopped: now.decided.stopped,
            stale: match listing.problem {
                Some(_) => listing.made.clone(),
                None => String::new(),
            },
        })
    }

    fn details(&self, key: &str, say: Say<'_>) -> Result<GalleryAnswer> {
        let look = self.reader.look(self.reader.entry(key)?, None, say)?;
        let picture = pictures::picture(&look.entry, &self.places.pictures());
        let now = self.now(self.reader.listing().unwrap_or_default())?;
        let found = self.reader.find(&look)?;
        let asked = self.asked(&look, &now.decided)?;
        let is_approved = now.decided.approved.get(key) == Some(&look.hash);
        let picture = picture.map(|path| path.to_string_lossy().into_owned());
        let needs = words::needs(&look, &found, &asked.steps);
        let facts = words::facts(
            &look,
            found,
            words::Asked {
                is_approved: is_approved && asked.hash == look.hash,
                told: self.setups.told(key),
                ..asked
            },
            picture.unwrap_or_default(),
        );
        Ok(GalleryAnswer::Details {
            item: item(&look.entry, &now),
            text: look.entry.blurb.clone(),
            needs,
            facts: Box::new(facts),
        })
    }

    fn approval(&self, look: &Look) -> Result<GalleryAnswer> {
        let now = self.now(self.reader.listing().unwrap_or_default())?;
        let found = self.reader.find(look)?;
        let asked = self.asked(look, &now.decided)?;
        let needs = words::needs(look, &found, &asked.steps);
        let facts = words::facts(look, found, asked, String::new());
        Ok(GalleryAnswer::Approval {
            item: item(&look.entry, &now),
            statement: words::statement(look),
            needs,
            facts: Box::new(facts),
        })
    }

    /// What the person is asked for: the content, and each change to a file of theirs
    /// that they did not allow yet, as it was shown.
    fn asked(&self, look: &Look, decided: &Decided) -> Result<words::Asked> {
        let key = &look.entry.key;
        let pending = self.setups.pending(key, look)?;
        let allowed = decided.changes.get(key);
        let is_new = |id: &String| !allowed.is_some_and(|allowed| allowed.contains(id));
        let new: Vec<_> = pending.iter().filter(|one| is_new(&one.id)).collect();
        let changes: BTreeSet<String> = new.iter().map(|one| one.id.clone()).collect();
        Ok(words::Asked {
            hash: card::hash_with(&look.hash, &new),
            steps: self.setups.shown(key, look, &pending, &changes),
            changes,
            is_approved: false,
            told: Vec::new(),
        })
    }

    /// Installs or updates what the person approved, by its hash. Nothing of any
    /// other content gets near the app.
    fn install(
        &self,
        key: &str,
        approved: Option<String>,
        ticket: &Ticket,
        say: Say<'_>,
    ) -> Result<GalleryAnswer> {
        let called_off = || refused("It was called off.");
        if ticket.is_called_off() {
            return Err(called_off());
        }
        let look = self.reader.look(self.reader.entry(key)?, None, say)?;
        if look.plan.mods.is_empty() && look.plan.layouts.is_empty() {
            return Err(refused(
                "This entry has no mod and no layout that can be installed.",
            ));
        }
        let decided = self.state.read()?;
        let asked = self.asked(&look, &decided)?;
        if approved.as_ref() == Some(&asked.hash) {
            let _hands = self.hands();
            // Whoever calls it off later finds the approval and takes that away.
            if ticket.is_called_off() {
                return Err(called_off());
            }
            self.state.change(|decided| {
                decided.approved.insert(key.to_owned(), look.hash.clone());
                let changes = decided.changes.entry(key.to_owned()).or_default();
                changes.extend(asked.changes);
                if changes.is_empty() {
                    decided.changes.remove(key);
                }
            })?;
        } else if decided.approved.get(key) != Some(&look.hash) || !asked.changes.is_empty() {
            return self.approval(&look);
        }
        let trouble = self.take_steps(&look, say)?;
        self.put(&look, trouble, say)
    }

    /// Runs what the entry needs. What fails is told later and holds nothing up;
    /// returned is what kept this from ending, which is told too.
    fn take_steps(&self, look: &Look, say: Say<'_>) -> Result<Option<String>> {
        let key = &look.entry.key;
        self.setups.runner.begin(key);
        // Whoever stops or removes it writes that down and ends the steps then. So
        // either it is read here, or the steps have begun by then.
        let decided = self.state.read()?;
        let may_run = decided.approved.get(key) == Some(&look.hash)
            && !decided.stopped
            && !decided.installed.get(key).is_some_and(|one| one.stopped);
        let ran = match may_run {
            true => self.setups.run(key, look, say),
            false => Ok(()),
        };
        self.setups.runner.rest();
        let Err(error) = ran else {
            return Ok(None);
        };
        self.log
            .say(format!("the steps of {key} could not be taken: {error}"));
        Ok(Some(format!(
            "Its steps could not be taken to the end, so what they made may be missing: {error}"
        )))
    }

    fn put(&self, look: &Look, trouble: Option<String>, say: Say<'_>) -> Result<GalleryAnswer> {
        let key = &look.entry.key;
        say("Installing");
        let before = self.state.read()?.installed.get(key).cloned();
        let may_run = |decided: &Decided| {
            if decided.approved.get(key) != Some(&look.hash) {
                return Err(refused("It was removed meanwhile."));
            }
            let before = decided.installed.get(key);
            Ok(!decided.stopped && !before.is_some_and(|before| before.stopped))
        };
        let put = self.bring_in(look, &may_run, |is_loaded| {
            let mut installed = Installed::new(&look.entry, look.hash.clone(), look.others.clone());
            let decided = self.state.change(|decided| {
                let before = decided.installed.get(key);
                installed.stopped = before.is_some_and(|before| before.stopped);
                decided.installed.insert(key.clone(), installed);
            })?;
            Ok((is_loaded, decided))
        });
        let ((is_loaded, decided), mut more) = match put {
            Ok(put) => put,
            Err(error) => {
                if self.record(key)?.is_none() {
                    self.restore(key, before.as_ref());
                }
                if before.is_none() && !self.state.read()?.approved.contains_key(key) {
                    // It was called off, maybe before its steps had ended.
                    self.setups.forget(key, &mut Vec::new());
                }
                return Err(error);
            }
        };
        self.make_room(&decided, look);
        let mut notes = if is_loaded {
            self.settle(key)
        } else {
            vec!["It is installed, but stopped, so nothing of it runs.".to_owned()]
        };
        notes.extend(trouble);
        // A step whose file changed meanwhile has its own note.
        let asks = |step: &GalleryStep| step.state == GalleryStepState::Asks;
        if is_loaded && self.asked(look, &decided)?.steps.iter().any(asks) {
            let more = "A script of it wants to change files of yours. Nothing was changed; \
                        its details show the difference, and installing it again asks for it.";
            notes.push(more.to_owned());
        }
        notes.append(&mut self.setups.told(key));
        notes.append(&mut more);
        self.done(key, notes)
    }

    /// Writes the entry into the app home if it may run, and then does the rest of
    /// what changes, all while the hands are held. What takes long comes before:
    /// whoever stops code waits for a few names to change and for nothing else.
    fn bring_in<T>(
        &self,
        look: &Look,
        may_run: &dyn Fn(&Decided) -> Result<bool>,
        rest: impl FnOnce(bool) -> Result<T>,
    ) -> Result<(T, Vec<String>)> {
        for _ in 0..MOST_TRIES {
            let ready = if may_run(&self.state.read()?)? {
                let made = self.setups.made(&look.entry.key, look);
                let (home, shipped) = (&self.home, &self.reader.shipped);
                Some(home.stage(&look.plan, shipped, Docking::Never, &made)?)
            } else {
                None
            };
            let _hands = self.hands();
            let is_wanted = may_run(&self.state.read()?)?;
            let notes = match &ready {
                Some(ready) if is_wanted => self.write(look, ready)?,
                // It was started meanwhile.
                None if is_wanted => None,
                _ => Some(Vec::new()),
            };
            if let Some(notes) = notes {
                return Ok((rest(is_wanted)?, notes));
            }
        }
        Err(yebisu_gallery::Error::Restless.into())
    }

    /// Puts what was made ready into the app home; not if that changed meanwhile.
    /// Code that runs already is ended first, so that old and new never run side by
    /// side. Returns what the person should know.
    fn write(&self, look: &Look, ready: &Staged) -> Result<Option<Vec<String>>> {
        let key = &look.entry.key;
        let write = || -> Result<Option<Vec<String>>> {
            let Some(record) = self.home.put(ready)? else {
                return Ok(None);
            };
            let mut notes = self.setups.undo(key)?;
            let decided = self.state.read()?;
            let allowed = decided.changes.get(key).cloned().unwrap_or_default();
            notes.extend(self.setups.apply(key, look, &record, &allowed)?);
            Ok(Some(notes))
        };
        let has_old = self.home.records()?.contains_key(key);
        // Python packages are found through a variable of the window.
        if has_old || self.setups.has_python(key) {
            self.window.hold(write)
        } else {
            write()
        }
    }

    /// After an update that failed: what was there before, or nothing.
    fn restore(&self, key: &str, before: Option<&Installed>) {
        let Some(before) = before else {
            return;
        };
        if let Err(error) = self.put_back(key, before, &|_| {}) {
            self.log.say(format!("cannot bring back {key}: {error}"));
            let _hands = self.hands();
            let _ = self.state.change(|decided| {
                decided.installed.remove(key);
            });
        }
    }

    /// Installs again what was installed, from the same commits.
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
        self.bring_in(&look, &may_run, |_| Ok(())).map(drop)
    }

    fn look_again(&self, key: &str, installed: &Installed, say: Say<'_>) -> Result<Look> {
        self.reader
            .look(installed.listed(key), Some(&installed.others), say)
    }

    /// Drops files of commits nobody needs, once they take much room.
    fn make_room(&self, decided: &Decided, look: &Look) {
        let installed = decided.installed.values();
        let kept: BTreeSet<String> = installed
            .flat_map(|one| one.others.values().chain([&one.commit]))
            .chain(look.others.values().chain([&look.entry.commit]))
            .cloned()
            .collect();
        if let Err(error) = self.reader.store.prune(&kept) {
            self.log.say(format!("cannot make room: {error}"));
        }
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

    fn record(&self, key: &str) -> Result<Option<Record>> {
        Ok(self.home.records()?.shift_remove(key))
    }

    /// The record of an entry that runs, or the reason why it does not.
    fn loaded(&self, key: &str) -> Result<Record> {
        if let Some(record) = self.record(key)? {
            return Ok(record);
        }
        let decided = self.state.read()?;
        Err(match decided.installed.get(key) {
            None => refused("It is not installed."),
            Some(_) if decided.stopped => refused("The gallery is stopped. Start it first."),
            Some(_) => refused("It is stopped. Start it first."),
        })
    }

    fn done(&self, key: &str, mut notes: Vec<String>) -> Result<GalleryAnswer> {
        let now = self.now(self.reader.listing().unwrap_or_default())?;
        let record = now.records.get(key);
        let installed = now.decided.installed.get(key);
        let entry = installed.map(|one| one.listed(key));
        let entry = now.listing.find(key).cloned().or(entry);
        if let Some(record) = record {
            notes.extend(record.notes.iter().cloned());
        }
        Ok(GalleryAnswer::Done {
            item: match entry {
                Some(entry) => item(&entry, &now),
                None => GalleryItem {
                    key: key.to_owned(),
                    ..GalleryItem::default()
                },
            },
            ways: record.map_or_else(Vec::new, |record| {
                record.entries.iter().take(32).map(words::way).collect()
            }),
            notes: words::most_notes(notes),
        })
    }

    fn run(&self, way: &Opener) -> Result<()> {
        self.window.herdr.run(&way.open, &way.args).map(drop)
    }

    fn open(&self, key: &str, way: usize) -> Result<GalleryAnswer> {
        let record = self.loaded(key)?;
        let opener = record
            .entries
            .get(way)
            .ok_or_else(|| refused("It has no such way to open."))?;
        self.window.ask();
        let state = self.window.wait(WINDOW_TIME, |state| {
            !matches!(state, State::Changing | State::Down)
        });
        if let State::GivenUp(why) = state {
            return Err(Error::Refused(why));
        }
        if let Some(layout) = &opener.layout {
            // What it needs runs in that one.
            if self.window.herdr.shown()?.layout != *layout {
                self.show(layout)?;
                thread::sleep(Duration::from_millis(300));
            }
        } else if words::is_command(opener)
            && let Some(first) = record.entries.first().filter(|first| *first != opener)
        {
            self.run(first)?;
        }
        self.run(opener)?;
        // A mod that fails does so on its first picture.
        thread::sleep(Duration::from_millis(300));
        let shown = self.window.herdr.shown().unwrap_or_default();
        self.done(key, errors_of(&record, &shown))
    }

    /// Leads the window away from the entry, as far as that is done by `end`.
    fn leave(&self, record: &Record, end: Instant) -> Result<()> {
        for _ in 0..MOST_DIALOGS {
            if Instant::now() > end {
                break;
            }
            let shown = self.window.herdr.shown()?;
            if record.layouts.values().any(|name| *name == shown.layout) {
                self.show_main()?;
            } else if is_shown(record, &shown) {
                // Closes the top one, which may belong to someone else above it.
                self.window.herdr.run("overlay.close", &Map::new())?;
            } else {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn show_main(&self) -> Result<()> {
        self.show("main")
    }

    fn show(&self, layout: &str) -> Result<()> {
        let mut args = Map::new();
        args.insert("name".to_owned(), layout.into());
        self.window.herdr.run("layout.switch", &args).map(drop)
    }

    /// Leads the window to a layout of Herdr's own, unless it shows one.
    fn show_shipped(&self) -> Result<()> {
        let layout = self.window.herdr.shown()?.layout;
        if SHIPPED_LAYOUTS.contains(&layout.as_str()) {
            return Ok(());
        }
        self.show_main()
    }

    fn close(&self, key: &str) -> Result<GalleryAnswer> {
        self.leave(&self.loaded(key)?, Instant::now() + WINDOW_TIME)?;
        self.done(key, Vec::new())
    }

    /// Takes the entries' files out of the app while nothing of them runs; with
    /// `is_all` every other mod too that Herdr does not bring itself.
    fn take_out(&self, keys: &[String], is_all: bool) -> Result<Vec<String>> {
        let mut has_code = is_all;
        // A window that does not answer is ended as it is.
        let mut answers = true;
        let end = Instant::now() + LEAVE_TIME;
        for key in keys {
            if let Some(record) = self.record(key)? {
                has_code |= !record.mods.is_empty();
                answers = answers && self.leave(&record, end).is_ok();
            }
        }
        if is_all && answers {
            // One that a mod wrote can show what it wrote too.
            let _ = self.show_shipped();
        }
        let take = || -> Result<Vec<String>> {
            let mut notes = Vec::new();
            for key in keys {
                self.home.remove(key)?;
                notes.append(&mut self.setups.undo(key)?);
            }
            if is_all {
                self.sort_others(true)?;
            }
            Ok(notes)
        };
        if has_code {
            self.window.hold(take)
        } else {
            take()
        }
    }

    fn remove(&self, key: &str, say: Say<'_>) -> Result<GalleryAnswer> {
        say("Removing");
        let runner = &self.setups.runner;
        let (hands, was_here) = runner.end_around(Some(key), || {
            let hands = self.hands();
            Ok::<_, Error>((hands, self.forget(key)?))
        })?;
        if !was_here {
            return self.called_off(key);
        }
        let record = self.record(key)?;
        let mut notes = self.take_out(&[key.to_owned()], false)?;
        self.setups.forget(key, &mut notes);
        drop(hands);
        let mods = record.iter().flat_map(|record| record.mods.values());
        notes.extend(
            mods.filter_map(|one| self.home.data(&one.to))
                .map(|folder| format!("What it saved stays in {}.", folder.display())),
        );
        self.done(key, notes)
    }

    /// Forgets that it is installed and approved, and calls off what was asked for.
    /// Says whether it was installed; an error if there is nothing of it at all.
    fn forget(&self, key: &str) -> Result<bool> {
        let decided = self.state.read()?;
        let is_here = decided.installed.contains_key(key) || self.record(key)?.is_some();
        let is_coming = self.coming.call_off(key);
        if !is_here && !is_coming && !decided.approved.contains_key(key) {
            return Err(refused("It is not installed."));
        }
        self.state.change(|decided| {
            decided.installed.remove(key);
            decided.approved.remove(key);
            decided.changes.remove(key);
        })?;
        Ok(is_here)
    }

    /// The answer about an entry that was not installed yet, once its steps have ended.
    fn called_off(&self, key: &str) -> Result<GalleryAnswer> {
        let mut notes = self.setups.undo(key)?;
        self.setups.forget(key, &mut notes);
        notes.push("Its installation was called off. Nothing of it is installed.".to_owned());
        self.done(key, notes)
    }

    fn stop(&self, key: &str, say: Say<'_>) -> Result<GalleryAnswer> {
        say("Stopping");
        let runner = &self.setups.runner;
        let (hands, was_here) = runner.end_around(Some(key), || {
            let hands = self.hands();
            if !self.state.read()?.installed.contains_key(key) {
                return Ok((hands, self.forget(key)?));
            }
            self.state.change(|decided| {
                if let Some(one) = decided.installed.get_mut(key) {
                    one.stopped = true;
                }
            })?;
            Ok::<_, Error>((hands, true))
        })?;
        if !was_here {
            return self.called_off(key);
        }
        let notes = self.take_out(&[key.to_owned()], false)?;
        drop(hands);
        self.done(key, notes)
    }

    fn stop_all(&self, say: Say<'_>) -> Result<GalleryAnswer> {
        say("Stopping");
        let _hands = self.setups.runner.end_around(None, || {
            let hands = self.hands();
            self.state.change(|decided| decided.stopped = true)?;
            Ok::<_, Error>(hands)
        })?;
        let keys: Vec<String> = self.home.records()?.into_keys().collect();
        // This answer has no notes.
        for note in self.take_out(&keys, true)? {
            say(&note);
            self.log.say(note);
        }
        Ok(GalleryAnswer::All { stopped: true })
    }

    fn start(&self, key: &str, say: Say<'_>) -> Result<GalleryAnswer> {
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
            return self.approval(&look);
        }
        say("Starting");
        let may_run = |decided: &Decided| {
            let is_installed = decided.installed.contains_key(key);
            if !is_installed || decided.approved.get(key) != Some(&look.hash) {
                return Err(refused("It was removed meanwhile."));
            }
            Ok(!decided.stopped)
        };
        let (is_loaded, mut more) = self.bring_in(&look, &may_run, |is_loaded| {
            // Last, so that it stays stopped if its files cannot be written.
            self.state.change(|decided| {
                if let Some(one) = decided.installed.get_mut(key) {
                    one.stopped = false;
                }
            })?;
            Ok(is_loaded)
        })?;
        let mut notes = if is_loaded {
            self.settle(key)
        } else {
            vec!["The whole gallery is stopped, so nothing of it runs yet.".to_owned()]
        };
        if !self.setups.is_finished(key, &look) {
            let more = "What it needs before it opens was not done to the end. Installing it \
                        again does the rest.";
            notes.push(more.to_owned());
        }
        notes.append(&mut more);
        self.done(key, notes)
    }

    fn start_all(&self, say: Say<'_>) -> Result<GalleryAnswer> {
        let decided = {
            let _hands = self.hands();
            let decided = self.state.change(|decided| decided.stopped = false)?;
            self.sort_others(false)?;
            decided
        };
        for (key, installed) in &decided.installed {
            let is_waiting = !installed.stopped
                && decided.approved.get(key) == Some(&installed.hash)
                && self.record(key)?.is_none();
            if !is_waiting {
                continue;
            }
            say(&format!("Starting {}", installed.name));
            if let Err(error) = self.put_back(key, installed, say) {
                self.log.say(format!("cannot start {key}: {error}"));
                say(&format!("{} cannot start: {error}", installed.name));
            }
        }
        Ok(GalleryAnswer::All { stopped: false })
    }
}

/// What Herdr says about the mods and layouts of an entry.
fn errors_of(record: &Record, shown: &Shown) -> Vec<String> {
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

fn item(entry: &Listed, now: &Now) -> GalleryItem {
    let installed = now.decided.installed.get(&entry.key);
    let record = now.records.get(&entry.key);
    let newest = now.listing.find(&entry.key);
    GalleryItem {
        installed: installed.is_some(),
        open: record.is_some_and(|record| is_shown(record, &now.shown)),
        stopped: installed.is_some() && record.is_none(),
        update: installed
            .zip(newest)
            .is_some_and(|(one, newest)| one.commit != newest.commit),
        tried: now
            .tries
            .get(&entry.key)
            .map_or_else(String::new, |one| one.to_string()),
        ..item_of(entry)
    }
}
