//! The stdio framed transport of `attach --proto 1`. A reader thread reads
//! frames from stdin; a writer thread writes them to stdout. The writer sends
//! control frames before data (appendix A9's priority queue): between any two
//! data chunks it sends every waiting control frame first. Each publication
//! goes on its own data channel, within that channel's credit.
use std::{
    collections::{BTreeMap, VecDeque},
    io::{BufRead, Write},
    sync::{Arc, Condvar, Mutex, MutexGuard},
};
use yebisu_mod_wire as wire;

/// What the reader thread hands to the foreground.
pub enum Inbound {
    /// A DATA frame. CREDIT frames are applied on the reader thread.
    Frame(wire::Frame),
    /// The renderer is gone: `None` for a CLOSE frame or the end of input at a
    /// frame boundary, `Some(reason)` for a broken stream.
    Closed(Option<String>),
}

/// One publication transfer: the PublishBegin control frame, the numbered
/// chunks on its data channel, then the PublishCommit control frame.
pub struct Transfer {
    pub channel: u32,
    pub begin: wire::Frame,
    pub chunks: Vec<wire::Frame>,
    pub commit: wire::Frame,
}

/// The transfer being sent. Its commit goes after its last chunk, so a
/// receiver never sees a commit before the bytes it covers.
struct Active {
    channel: u32,
    chunks: VecDeque<wire::Frame>,
    commit: wire::Frame,
}

#[derive(Default)]
struct Queues {
    control: VecDeque<wire::Frame>,
    /// The newest publication not yet started; a newer one replaces it, so a
    /// slow reader gets the latest state rather than a backlog (appendix A9).
    waiting: Option<Transfer>,
    active: Option<Active>,
    credit: BTreeMap<u32, wire::Credit>,
    closed: bool,
}

struct Shared {
    queues: Mutex<Queues>,
    wake: Condvar,
}

/// The sending half, shared by everything that writes to the renderer.
#[derive(Clone)]
pub struct Outbound {
    shared: Arc<Shared>,
}

impl Outbound {
    fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                queues: Mutex::new(Queues::default()),
                wake: Condvar::new(),
            }),
        }
    }
    fn lock(&self) -> MutexGuard<'_, Queues> {
        // A panic while holding the lock leaves plain queues behind; keep going.
        self.shared
            .queues
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
    fn change(&self, change: impl FnOnce(&mut Queues)) {
        change(&mut self.lock());
        self.shared.wake.notify_all();
    }
    /// Queue one control frame (channel 0).
    pub fn control(&self, frame: wire::Frame) {
        self.change(|queues| queues.control.push_back(frame));
    }
    /// Queue a publication; it replaces an earlier one that has not started.
    pub fn publish(&self, transfer: Transfer) {
        self.change(|queues| queues.waiting = Some(transfer));
    }
    /// Stop writing: frames still queued are dropped.
    pub fn close(&self) {
        self.change(|queues| queues.closed = true);
    }
    /// The renderer returned `bytes` of credit on `channel`. Credit for a
    /// transfer that already finished is ignored; more than the channel's
    /// reservation is a protocol error.
    fn credit(&self, channel: u32, bytes: usize) -> wire::Result<()> {
        let mut queues = self.lock();
        let result = match queues.credit.get_mut(&channel) {
            Some(credit) => credit.replenish(bytes),
            None => Ok(()),
        };
        drop(queues);
        self.shared.wake.notify_all();
        result
    }
    /// The next frame to write, waiting while nothing can be sent.
    fn next(&self) -> Option<wire::Frame> {
        let mut queues = self.lock();
        loop {
            if let Some(frame) = queues.control.pop_front() {
                return Some(frame);
            }
            if queues.closed {
                return None;
            }
            if queues.active.is_none()
                && let Some(transfer) = queues.waiting.take()
            {
                queues
                    .credit
                    .insert(transfer.channel, wire::Credit::default());
                queues.active = Some(Active {
                    channel: transfer.channel,
                    chunks: transfer.chunks.into(),
                    commit: transfer.commit,
                });
                return Some(transfer.begin);
            }
            let Queues { active, credit, .. } = &mut *queues;
            let next = active.as_ref().map(|transfer| {
                (
                    transfer.channel,
                    transfer.chunks.front().map(|chunk| chunk.payload.len()),
                )
            });
            match next {
                Some((channel, None)) => {
                    credit.remove(&channel);
                    return active.take().map(|done| done.commit);
                }
                Some((channel, Some(bytes))) => {
                    // Counted when sent; the renderer returns it after it moves
                    // the chunk into its reservation (appendix A9).
                    if let Some(available) = credit.get_mut(&channel)
                        && available.consume(bytes).is_ok()
                    {
                        return active
                            .as_mut()
                            .and_then(|transfer| transfer.chunks.pop_front());
                    }
                }
                None => {}
            }
            queues = self
                .shared
                .wake
                .wait(queues)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

/// Start the reader and writer threads on this process's stdin and stdout.
pub fn start() -> (async_channel::Receiver<Inbound>, Outbound) {
    let out = Outbound::new();
    let writer = out.clone();
    std::thread::Builder::new()
        .name("attach-writer".into())
        .spawn(move || {
            while let Some(frame) = writer.next() {
                // One lock per frame: a whole frame is written at once even if
                // something else in the process prints to stdout.
                let mut stdout = std::io::stdout().lock();
                let written = frame
                    .write_to(&mut stdout)
                    .map_err(|error| error.to_string())
                    .and_then(|()| stdout.flush().map_err(|error| error.to_string()));
                if let Err(error) = written {
                    eprintln!("attach: writing to the renderer failed: {error}");
                    writer.close();
                    break;
                }
            }
        })
        .expect("spawn the attach writer thread");
    let (sender, receiver) = async_channel::bounded(64);
    let credit = out.clone();
    std::thread::Builder::new()
        .name("attach-reader".into())
        .spawn(move || {
            let closed = read(&credit, &sender);
            let _ = sender.send_blocking(Inbound::Closed(closed));
        })
        .expect("spawn the attach reader thread");
    (receiver, out)
}

/// Read frames until the stream ends; return why it ended.
fn read(credit: &Outbound, sender: &async_channel::Sender<Inbound>) -> Option<String> {
    let mut input = std::io::stdin().lock();
    loop {
        // The end of input between frames is a clean close; inside one it is not.
        match input.fill_buf() {
            Ok([]) => return None,
            Ok(_) => {}
            Err(error) => return Some(error.to_string()),
        }
        // The header is checked before the payload is allocated.
        let frame = match wire::Frame::read_from(&mut input) {
            Ok(frame) => frame,
            Err(error) => return Some(format!("frame: {error}")),
        };
        match frame.kind {
            wire::FrameKind::Close => return None,
            wire::FrameKind::Credit => {
                let Ok(bytes) = <[u8; 4]>::try_from(frame.payload.as_slice()) else {
                    return Some("credit length".into());
                };
                if let Err(error) = credit.credit(frame.channel, u32::from_le_bytes(bytes) as usize)
                {
                    return Some(format!("credit: {error}"));
                }
            }
            wire::FrameKind::Data => {
                if sender.send_blocking(Inbound::Frame(frame)).is_err() {
                    return None;
                }
            }
        }
    }
}
