//! What waits for the client: control messages in order, and of each window
//! only the newest scene. The main thread puts in, one writer thread per link
//! takes out; nobody holds the lock while painting, encoding or writing.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use yebisu_scene_wire::{HostControl, Notes, Scene, Viewport};

/// More than this waiting means that the client no longer reads.
const MAX_ITEMS: usize = 1024;
/// Notifications kept for the next client; of more the oldest go.
const MAX_NOTICES: usize = 32;
/// Folders that one client may look at; of more the oldest go.
const MAX_OPENED: usize = 64;

/// A scene on its way, with what is under it.
#[derive(Clone)]
pub(crate) struct Shot {
    pub scene: Arc<Scene>,
    pub notes: Arc<Notes>,
    /// Made for a step of a fling: if it shows nothing new, the fling is over.
    pub after_fling: bool,
}

/// Sent in the order it was put in, always before a scene put in later.
pub(crate) enum Item {
    Control(Box<HostControl>),
    /// This window fills the client from now on.
    Main(u32),
    Closed(u32),
}

/// What the writer has to do next, in the order of the fields.
#[derive(Default)]
pub(crate) struct Work {
    pub restart: Option<Restart>,
    /// Epoch and frame.
    pub acknowledged: Vec<(u32, u32)>,
    pub items: VecDeque<Item>,
    pub shot: Option<Shot>,
}

/// The client starts over: a new size, or it lost what it had.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Restart {
    pub epoch: u32,
    pub viewport: Viewport,
}

/// What is told to a client that comes later.
#[derive(Default)]
struct Kept {
    /// What was said about notifications while nobody was there, the last word
    /// for each tag.
    notices: VecDeque<HostControl>,
    /// Stands until another one takes its place. Empty when there is none.
    badge: String,
}

impl Kept {
    fn notice(&mut self, control: HostControl) {
        let Some(tag) = notice_tag(&control).map(str::to_owned) else {
            return;
        };
        if !tag.is_empty() {
            self.notices.retain(|old| notice_tag(old) != Some(&tag));
        }
        self.notices.push_back(control);
        if self.notices.len() > MAX_NOTICES {
            // An end matters only to a client that saw the beginning.
            let is_end = |notice: &HostControl| matches!(notice, HostControl::NotifyEnd { .. });
            let oldest = self.notices.iter().position(is_end).unwrap_or(0);
            self.notices.remove(oldest);
        }
    }
}

/// `None` when it is about something else.
fn notice_tag(control: &HostControl) -> Option<&str> {
    match control {
        HostControl::Notify { tag, .. } | HostControl::NotifyEnd { tag } => Some(tag),
        _ => None,
    }
}

/// The folder to look at for a place that the client is asked to open. A file by
/// itself has none.
fn opened_folder(control: &HostControl) -> Option<PathBuf> {
    let HostControl::OpenFile { path, reveal } = control else {
        return None;
    };
    let place = Path::new(path);
    if *reveal {
        return Some(place.parent().unwrap_or(place).to_owned());
    }
    path.ends_with('/').then(|| place.components().collect())
}

#[derive(Default)]
struct State {
    /// The link the contents are for; 0 when nobody is attached.
    link: u64,
    /// The folders that this link was asked to open.
    opened: VecDeque<PathBuf>,
    kept: Kept,
    work: Work,
    shots: VecDeque<Shot>,
    /// The writer could send a scene at once.
    ready: bool,
    /// Too much waits: the writer ends the link.
    broken: bool,
}

#[derive(Default)]
pub(crate) struct Outbox {
    state: Mutex<State>,
    changed: Condvar,
}

impl Outbox {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Empties the box for a new link, which ends the one before. `hello` is its
    /// first message, then comes what was kept for it.
    pub fn open(&self, link: u64, hello: HostControl) {
        let mut state = self.state();
        let mut kept = std::mem::take(&mut state.kept);
        let badge = (!kept.badge.is_empty()).then(|| HostControl::Badge {
            text: kept.badge.clone(),
        });
        let notices = std::mem::take(&mut kept.notices);
        let first = [hello].into_iter().chain(badge).chain(notices);
        let items = first.map(|control| Item::Control(Box::new(control)));
        *state = State {
            link,
            kept,
            work: Work {
                items: items.collect(),
                ..Work::default()
            },
            ..State::default()
        };
        drop(state);
        self.changed.notify_all();
    }

    /// Ends `link`; false when another one took its place already.
    pub fn close(&self, link: u64) -> bool {
        let mut state = self.state();
        if state.link != link {
            return false;
        }
        *state = State {
            kept: std::mem::take(&mut state.kept),
            ..State::default()
        };
        drop(state);
        self.changed.notify_all();
        true
    }

    /// The link that is attached; 0 when there is none.
    pub fn link(&self) -> u64 {
        self.state().link
    }

    pub fn is_attached(&self) -> bool {
        self.link() != 0
    }

    /// Whether a scene painted now would leave at once. Painting earlier only
    /// makes pictures that are old when they arrive.
    pub fn wants_scene(&self, link: u64) -> bool {
        let state = self.state();
        state.link == link && state.ready && state.shots.is_empty()
    }

    fn change(&self, link: Option<u64>, change: impl FnOnce(&mut State)) {
        self.change_in(self.state(), link, change);
    }

    fn change_in(
        &self,
        mut state: MutexGuard<'_, State>,
        link: Option<u64>,
        change: impl FnOnce(&mut State),
    ) {
        let other = link.is_some_and(|link| link != state.link);
        if state.link == 0 || state.broken || other {
            return;
        }
        change(&mut state);
        if state.work.items.len() > MAX_ITEMS {
            log::warn!("remote window: the client does not read, the link ends");
            state.work = Work::default();
            state.broken = true;
        }
        drop(state);
        self.changed.notify_all();
    }

    /// When nobody is attached, only notifications and the badge are kept.
    pub fn post(&self, control: HostControl) {
        let mut state = self.state();
        if let HostControl::Badge { text } = &control {
            state.kept.badge.clone_from(text);
        }
        if state.link == 0 {
            state.kept.notice(control);
            return;
        }
        self.change_in(state, None, |state| {
            if let Some(folder) = opened_folder(&control) {
                state.opened.retain(|old| *old != folder);
                state.opened.push_back(folder);
                if state.opened.len() > MAX_OPENED {
                    state.opened.pop_front();
                }
            }
            state.work.items.push_back(Item::Control(Box::new(control)));
        });
    }

    /// For this link only, not for one that took its place meanwhile.
    pub fn answer(&self, link: u64, control: HostControl) {
        self.change(Some(link), |state| {
            state.work.items.push_back(Item::Control(Box::new(control)));
        });
    }

    /// The folders that this link was asked to open.
    pub fn opened(&self, link: u64) -> Vec<PathBuf> {
        let state = self.state();
        let opened = state.opened.iter().filter(|_| state.link == link);
        opened.cloned().collect()
    }

    /// Announces the window that fills the client.
    pub fn set_main(&self, link: u64, window: u32) {
        self.change(Some(link), |state| {
            state.work.items.push_back(Item::Main(window));
        });
    }

    pub fn close_window(&self, window: u32) {
        self.change(None, |state| {
            state.shots.retain(|shot| shot.scene.window != window);
            state.work.items.push_back(Item::Closed(window));
        });
    }

    /// Replaces a scene of the same window that still waits.
    pub fn show(&self, link: u64, mut shot: Shot) {
        self.change(Some(link), |state| {
            let window = shot.scene.window;
            state.shots.retain(|old| {
                shot.after_fling |= old.scene.window == window && old.after_fling;
                old.scene.window != window
            });
            state.shots.push_back(shot);
        });
    }

    /// Waits until everything put in has left, for `time` at most.
    pub fn flush(&self, link: u64, time: Duration) {
        let on_its_way =
            |state: &mut State| state.link == link && !(state.ready && state.shots.is_empty());
        let state = self
            .changed
            .wait_timeout_while(self.state(), time, on_its_way);
        drop(state);
    }

    /// The scenes that wait have the old size or are for lost textures.
    pub fn restart(&self, link: u64, restart: Restart) {
        self.change(Some(link), |state| {
            state.work.restart = Some(restart);
            state.work.acknowledged.clear();
            state.shots.clear();
        });
    }

    pub fn acknowledge(&self, link: u64, epoch: u32, frame: u32) {
        self.change(Some(link), |state| {
            // Cumulative, so one per epoch says it all.
            state.work.acknowledged.retain(|(old, _)| *old != epoch);
            state.work.acknowledged.push((epoch, frame));
        });
    }

    /// Waits for work of `link`; `None` when the link has ended. A scene comes
    /// only when `ready`. The flag tells that the main thread may paint again.
    pub fn take(&self, link: u64, ready: bool, may_paint: impl Fn()) -> Option<Work> {
        let mut state = self.state();
        loop {
            if state.link != link || state.broken {
                return None;
            }
            let work = &state.work;
            let waits = work.restart.is_some()
                || !work.acknowledged.is_empty()
                || !work.items.is_empty()
                || (ready && !state.shots.is_empty());
            if waits {
                let mut work = std::mem::take(&mut state.work);
                if ready {
                    work.shot = state.shots.pop_front();
                }
                state.ready = false;
                return Some(work);
            }
            if ready && !state.ready {
                state.ready = true;
                may_paint();
                self.changed.notify_all();
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
