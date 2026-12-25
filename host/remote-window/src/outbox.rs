//! What waits for the client: control messages in order, and of each window
//! only the newest scene. The main thread puts in, one writer thread per link
//! takes out; nobody holds the lock while painting, encoding or writing.

use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use yebisu_scene_wire::{HostControl, Notes, Scene, Viewport};

/// More than this waiting means that the client no longer reads.
const MAX_ITEMS: usize = 1024;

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

#[derive(Default)]
struct State {
    /// The link the contents are for; 0 when nobody is attached.
    link: u64,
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

    /// Empties the box for a new link, which ends the one before.
    pub fn open(&self, link: u64) {
        *self.state() = State {
            link,
            ..State::default()
        };
        self.changed.notify_all();
    }

    /// Ends `link`; false when another one took its place already.
    pub fn close(&self, link: u64) -> bool {
        let mut state = self.state();
        if state.link != link {
            return false;
        }
        *state = State::default();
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
        let mut state = self.state();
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

    /// Dropped when nobody is attached.
    pub fn post(&self, control: HostControl) {
        self.change(None, |state| {
            state.work.items.push_back(Item::Control(Box::new(control)));
        });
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
