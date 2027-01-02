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
    install::{Home, Opener, Record, Records, SHIPPED_LAYOUTS},
    place::Kind,
    state::{State as Decided, StateFile},
};
use yebisu_scene_wire::{
    GalleryAnswer, GalleryAsk, GalleryItem, GalleryKind, GalleryStepState, limits::MAX_GALLERY_PAGE,
};

use super::{
    bring::{WINDOW_TIME, errors_of},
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

/// For leading the window away from what ends. It ends all the same.
const LEAVE_TIME: Duration = Duration::from_secs(10);
/// Dialogs of one entry that lie above each other.
const MOST_DIALOGS: usize = 6;

pub(super) type Say<'a> = &'a dyn Fn(&str);

pub struct Gallery {
    pub(super) places: Places,
    pub(super) reader: Reader,
    pub(super) state: StateFile,
    pub(super) home: Home,
    pub(super) window: Window,
    pub(super) log: Arc<Log>,
    pub(super) setups: Setups,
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

pub(super) fn refused(text: &str) -> Error {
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

    pub(super) fn hands(&self) -> MutexGuard<'_, ()> {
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
        let keys: Vec<String> = decided.installed.keys().cloned().collect();
        self.remember(&keys)?;
        for key in self.home.records()?.keys() {
            if !may_run(key) {
                self.log.say(format!("took out what may not run: {key}"));
                self.home.remove(key)?;
            } else if !self.setups.is_whole(key) {
                self.log
                    .say(format!("puts in again what is not whole: {key}"));
                self.home.remove(key)?;
            }
        }
        let records = self.home.records()?;
        for note in self
            .setups
            .undo_others(&|key| records.contains_key(key), &keys)?
        {
            self.log.say(note);
        }
        self.sort_others(decided.stopped)?;
        for (key, installed) in &decided.installed {
            if may_run(key) && !records.contains_key(key) {
                // Why not is written down for the person.
                let _ = self.bring_back(key, installed, &|_| {});
            }
        }
        if let Err(error) = self.setups.tidy_all(&decided.installed) {
            self.log
                .say(format!("cannot tidy up after the entries: {error}"));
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
            GalleryAsk::Approve { key, hash } => self.install(&key, Some(&hash), ticket, say),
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
        let mut look = self.reader.look(self.reader.entry(key)?, None, say)?;
        let picture = pictures::picture(&look.entry, &self.places.pictures());
        let now = self.now(self.reader.listing().unwrap_or_default())?;
        let installed = now.decided.installed.get(key);
        let named = self.name(&mut look, installed);
        let mut told = self.troubles(&look, installed);
        told.extend(
            named
                .err()
                .map(|error| format!("It cannot be installed as things are: {error}.")),
        );
        told.append(&mut self.setups.told(key));
        let found = self.reader.find(&look)?;
        let asked = self.asked(&look, &now.decided)?;
        let picture = picture.map(|path| path.to_string_lossy().into_owned());
        let needs = words::needs(&look, &found, &asked.steps);
        let asked = words::Asked { told, ..asked };
        let facts = words::facts(&look, found, asked, picture.unwrap_or_default());
        Ok(GalleryAnswer::Details {
            item: item(&look.entry, &now),
            text: look.entry.blurb.clone(),
            needs,
            facts: Box::new(facts),
        })
    }

    pub(super) fn approval(
        &self,
        look: &Look,
        decided: &Decided,
        asked: words::Asked,
    ) -> Result<GalleryAnswer> {
        let now = self.now(self.reader.listing().unwrap_or_default())?;
        let found = self.reader.find(look)?;
        let mut asked = asked;
        for step in &mut asked.steps {
            // The card says what a yes changes, and this is there already.
            if step.state == GalleryStepState::Done {
                step.difference.clear();
            }
        }
        let needs = words::needs(look, &found, &asked.steps);
        let asked = words::Asked {
            is_approved: false,
            told: self.troubles(look, decided.installed.get(&look.entry.key)),
            ..asked
        };
        let facts = words::facts(look, found, asked, String::new());
        Ok(GalleryAnswer::Approval {
            item: item(&look.entry, &now),
            statement: words::statement(look),
            needs,
            facts: Box::new(facts),
        })
    }

    /// The changes to files of the person that they said yes to.
    pub(super) fn allowed(&self, key: &str, decided: &Decided) -> BTreeSet<String> {
        let mut allowed = decided.changes.get(key).cloned().unwrap_or_default();
        allowed.append(&mut self.setups.standing(key));
        allowed
    }

    /// Writes down what these entries have in place as allowed. It is for before that is
    /// taken back, so that it comes back without a question.
    pub(super) fn remember(&self, keys: &[String]) -> Result<()> {
        let decided = self.state.read()?;
        let mut more = Vec::new();
        for key in keys
            .iter()
            .filter(|key| decided.installed.contains_key(*key))
        {
            let allowed = self.allowed(key, &decided);
            if decided.changes.get(key).map_or(0, BTreeSet::len) < allowed.len() {
                more.push((key.clone(), allowed));
            }
        }
        if !more.is_empty() {
            self.state.change(|decided| decided.changes.extend(more))?;
        }
        Ok(())
    }

    /// What the person is asked for: the content, and each change to a file of theirs
    /// that they did not allow yet, as it was shown.
    pub(super) fn asked(&self, look: &Look, decided: &Decided) -> Result<words::Asked> {
        let key = &look.entry.key;
        let pending = self.setups.pending(key, look)?;
        let allowed = self.allowed(key, decided);
        let is_new = |id: &String| !allowed.contains(id);
        let new: Vec<_> = pending.iter().filter(|one| is_new(&one.id)).collect();
        let changes: BTreeSet<String> = new.iter().map(|one| one.id.clone()).collect();
        let is_approved = decided.approved.get(key) == Some(&look.hash);
        Ok(words::Asked {
            hash: card::hash_with(look, &new),
            steps: self
                .setups
                .shown(key, look, &pending, &changes, is_approved),
            is_approved: is_approved && changes.is_empty(),
            changes,
            told: Vec::new(),
        })
    }

    /// Drops files of commits nobody needs, once they take much room.
    pub(super) fn make_room(&self, decided: &Decided, look: &Look) {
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

    pub(super) fn record(&self, key: &str) -> Result<Option<Record>> {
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

    pub(super) fn done(&self, key: &str, mut notes: Vec<String>) -> Result<GalleryAnswer> {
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
            self.remember(keys)?;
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
        notes.append(&mut self.setups.kept(key));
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
            // An update that is under way goes no further.
            self.coming.call_off(key);
            self.state.change(|decided| {
                if let Some(one) = decided.installed.get_mut(key) {
                    one.stopped = true;
                    one.trouble.clear();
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
            if let Err(error) = self.bring_back(key, installed, say) {
                say(&format!("{} cannot start: {error}", installed.name));
            }
        }
        Ok(GalleryAnswer::All { stopped: false })
    }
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
