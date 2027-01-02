//! File pickers. The dialog is the client's, the files are the host's: a mod
//! asks, the client browses, and the answer is a list of host paths. A picker
//! stays open while no client is there and is asked for again by the next one.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use futures::channel::oneshot::{Receiver, Sender, channel};
use gpui::BackgroundExecutor;
use yebisu_scene_wire::{HostControl, Pick};

use crate::{files, outbox::Outbox};

/// Paths of one answer.
const MAX_PICKED: usize = 1000;
/// In the place of a picker's number, which begin at 1: the client looks at a
/// folder that `open_file` named.
const NO_PICKER: u32 = 0;

type Files = anyhow::Result<Option<Vec<PathBuf>>>;
type Place = anyhow::Result<Option<PathBuf>>;

enum Asker {
    Files(Sender<Files>),
    Place(Sender<Place>),
}

struct Open {
    pick: Pick,
    /// Where the picker starts.
    folder: PathBuf,
    asker: Asker,
}

#[derive(Default)]
struct State {
    last: u32,
    open: BTreeMap<u32, Open>,
}

pub(crate) struct Pickers {
    outbox: Arc<Outbox>,
    state: RefCell<State>,
    executor: RefCell<Option<BackgroundExecutor>>,
}

impl Pickers {
    pub fn new(outbox: Arc<Outbox>) -> Self {
        Self {
            outbox,
            state: RefCell::default(),
            executor: RefCell::default(),
        }
    }

    /// Where folders are read.
    pub fn read_on(&self, executor: BackgroundExecutor) {
        *self.executor.borrow_mut() = Some(executor);
    }

    pub fn files(&self, pick: Pick) -> Receiver<Files> {
        let (asker, answer) = channel();
        self.ask(pick, home(), Asker::Files(asker));
        answer
    }

    pub fn place(&self, folder: &Path, name: &str) -> Receiver<Place> {
        let (asker, answer) = channel();
        let pick = Pick {
            new_name: Some(name.to_owned()),
            ..Pick::default()
        };
        let folder = if folder.is_absolute() {
            folder.to_owned()
        } else {
            home()
        };
        self.ask(pick, folder, Asker::Place(asker));
        answer
    }

    fn ask(&self, pick: Pick, folder: PathBuf, asker: Asker) {
        let mut state = self.state.borrow_mut();
        state.last += 1;
        let id = state.last;
        self.outbox.post(HostControl::Pick {
            id,
            pick: pick.clone(),
        });
        state.open.insert(
            id,
            Open {
                pick,
                folder,
                asker,
            },
        );
    }

    /// For a client that has just come.
    pub fn ask_again(&self) {
        for (id, open) in &self.state.borrow().open {
            self.outbox.post(HostControl::Pick {
                id: *id,
                pick: open.pick.clone(),
            });
        }
    }

    /// Only absolute paths count; without any it is as if cancelled.
    pub fn picked(&self, id: u32, paths: Option<Vec<String>>) {
        let Some(open) = self.state.borrow_mut().open.remove(&id) else {
            return;
        };
        let paths = paths.unwrap_or_default().into_iter().map(PathBuf::from);
        let mut paths: Vec<_> = paths
            .filter(|path| path.is_absolute())
            .take(MAX_PICKED)
            .collect();
        if !open.pick.multiple {
            paths.truncate(1);
        }
        match open.asker {
            Asker::Files(asker) => {
                let _ = asker.send(Ok((!paths.is_empty()).then_some(paths)));
            }
            Asker::Place(asker) => {
                let _ = asker.send(Ok(paths.pop()));
            }
        }
    }

    /// Lists a folder away from the main thread, while its picker is open.
    pub fn browse(&self, link: u64, id: u32, path: String, offset: u32) {
        if id == NO_PICKER {
            return self.look(link, path, offset);
        }
        let state = self.state.borrow();
        let (Some(open), Some(executor)) = (state.open.get(&id), &*self.executor.borrow()) else {
            return;
        };
        let path = if path.is_empty() {
            open.folder.clone()
        } else {
            PathBuf::from(path)
        };
        let outbox = self.outbox.clone();
        executor
            .spawn(async move {
                let page = files::page(&path, offset);
                outbox.post(HostControl::Folder { id, page });
            })
            .detach();
    }

    /// Lists a folder that this link was asked to open, or one below it.
    fn look(&self, link: u64, path: String, offset: u32) {
        let Some(executor) = &*self.executor.borrow() else {
            return;
        };
        let outbox = self.outbox.clone();
        executor
            .spawn(async move {
                let page = files::opened_page(&outbox.opened(link), &path, offset);
                let id = NO_PICKER;
                outbox.answer(link, HostControl::Folder { id, page });
            })
            .detach();
    }
}

fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(test)]
#[path = "pickers_tests.rs"]
mod tests;
