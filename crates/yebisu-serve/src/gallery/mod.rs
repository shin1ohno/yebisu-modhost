//! The gallery's part of the link. Requests are answered by five threads, each one at a
//! time: `list`; what ends code; `details`; what opens and closes; and what installs,
//! which can take long when an entry has to be built. So nothing an entry does can hold
//! up the first two, and while one is built the others can be read and used.

mod before;
mod bring;
mod card;
mod coming;
mod difference;
mod entry;
mod in_app;
mod journal;
mod kept;
mod layers;
mod made;
mod made_keys;
mod merge;
mod needed;
mod pages;
mod pictures;
mod placing;
pub mod refresh;
mod results;
mod runner;
mod setup;
mod started;
mod without;
mod words;
mod work;
mod written;

use std::{
    sync::{
        Arc,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
};

use yebisu_scene_wire::{GalleryAnswer, GalleryAsk, GalleryItem, GalleryKind};

pub use entry::Reader;
pub use runner::Runner;
pub use setup::{Setups, python_folders};
pub use started::prepare;
pub use work::Gallery;

use coming::Ticket;

use crate::{Result, client::Client};

const QUEUE: usize = 64;

struct Job {
    client: Arc<Client>,
    id: u32,
    ask: GalleryAsk,
    ticket: Ticket,
}

pub struct Desk {
    gallery: Arc<Gallery>,
    lists: SyncSender<Job>,
    ends: SyncSender<Job>,
    looks: SyncSender<Job>,
    shows: SyncSender<Job>,
    work: SyncSender<Job>,
}

impl Desk {
    pub fn open(gallery: Arc<Gallery>) -> Result<Self> {
        let start = |name: &str| -> Result<SyncSender<Job>> {
            let (send, jobs) = sync_channel(QUEUE);
            let gallery = gallery.clone();
            thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || work_off(&gallery, &jobs))?;
            Ok(send)
        };
        Ok(Self {
            lists: start("yebisu-list")?,
            ends: start("yebisu-stop")?,
            looks: start("yebisu-details")?,
            shows: start("yebisu-open")?,
            work: start("yebisu-gallery")?,
            gallery,
        })
    }

    /// Queues a request. Its answers go to the client, if it is still there.
    pub fn ask(&self, client: &Arc<Client>, id: u32, ask: GalleryAsk) {
        let queue = match ask {
            GalleryAsk::List { .. } => &self.lists,
            GalleryAsk::Stop { .. } | GalleryAsk::Remove { .. } => &self.ends,
            GalleryAsk::Details { .. } => &self.looks,
            GalleryAsk::Open { .. } | GalleryAsk::Close { .. } => &self.shows,
            _ => &self.work,
        };
        let ticket = match &ask {
            GalleryAsk::Install { key } | GalleryAsk::Approve { key, .. } => {
                self.gallery.coming.ask(key)
            }
            _ => Ticket::default(),
        };
        let job = Job {
            client: client.clone(),
            id,
            ask,
            ticket,
        };
        client.count_question(true);
        if queue.try_send(job).is_err() {
            let busy = "The host is busy with the gallery. Try again later.";
            client.answer(id, failed(busy));
            client.count_question(false);
        }
    }
}

fn work_off(gallery: &Gallery, jobs: &Receiver<Job>) {
    while let Ok(job) = jobs.recv() {
        let Job {
            client,
            id,
            ask,
            ticket,
        } = job;
        let say = |text: &str| {
            let text = text.to_owned();
            client.answer(id, GalleryAnswer::Progress { text });
        };
        let answer = gallery.answer(ask, &ticket, &say);
        let answer = answer.unwrap_or_else(|error| failed(&error.to_string()));
        client.answer(id, pages::fitting(id, answer));
        client.count_question(false);
    }
}

fn failed(text: &str) -> GalleryAnswer {
    GalleryAnswer::Failed {
        text: yebisu_gallery::shorten(text, 2000),
    }
}

fn kind_of(kind: yebisu_gallery::place::Kind) -> GalleryKind {
    match kind {
        yebisu_gallery::place::Kind::Mod => GalleryKind::Mod,
        yebisu_gallery::place::Kind::Layout => GalleryKind::Layout,
    }
}

/// An entry without what this host knows about it.
fn item_of(entry: &yebisu_gallery::index::Listed) -> GalleryItem {
    GalleryItem {
        key: entry.key.clone(),
        kind: kind_of(entry.kind),
        name: entry.name.clone(),
        author: entry.owner().to_owned(),
        summary: entry.blurb.clone(),
        place: entry.place(),
        stars: entry.stars,
        ..GalleryItem::default()
    }
}
