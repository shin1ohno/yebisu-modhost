//! One client's connection: what goes to it, in order, and where its messages go.

use std::{
    io::Write,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use yebisu_scene_wire::{ClientControl, ClientMessage, GalleryAnswer, HostControl, Viewport};

use crate::Result;

/// Messages on their way to the client. A full queue slows the window down,
/// which sends no more than two pictures ahead anyway.
const QUEUE: usize = 256;
/// A download can take longer; its outcome is in the next list then.
const ANSWER_TIME: Duration = Duration::from_secs(30);

enum Out {
    Bytes(Vec<u8>),
    /// Everything before was said; close.
    End,
}

/// Where the client's messages go.
#[derive(Clone)]
pub enum Way {
    /// No window yet: they are answered here.
    Here,
    Window(Arc<UnixStream>),
}

/// What the client said about itself, as a hello of now.
#[derive(Clone, Debug)]
pub struct Greeting {
    hello: ClientControl,
    pub epoch: u32,
    pub viewport: Viewport,
}

pub struct Client {
    pub id: u64,
    out: SyncSender<Out>,
    stream: UnixStream,
    greeting: Mutex<Greeting>,
    way: Mutex<Way>,
    /// Questions about the gallery that were not answered yet.
    questions: AtomicUsize,
    is_closed: AtomicBool,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Greeting {
    /// Nothing if it is no hello.
    pub fn new(hello: ClientControl, epoch: u32) -> Option<Self> {
        let viewport = hello.viewport()?;
        matches!(hello, ClientControl::Hello { .. }).then_some(Self {
            hello,
            epoch,
            viewport,
        })
    }

    /// Takes in what the client changed since, so that a window that comes later
    /// hears of it.
    fn update(&mut self, message: &ClientMessage, at: u32) {
        let ClientControl::Hello {
            width,
            height,
            scale,
            dark,
            reduce_motion,
            ..
        } = &mut self.hello
        else {
            return;
        };
        match message {
            ClientMessage::Resync(_) => self.epoch = at,
            ClientMessage::Control(control) => {
                if let Some(viewport) = control.viewport() {
                    (*width, *height, *scale) = (viewport.width, viewport.height, viewport.scale);
                    (self.viewport, self.epoch) = (viewport, at);
                }
                if let ClientControl::Appearance {
                    dark: now_dark,
                    reduce_motion: now_reduced,
                } = control
                {
                    (*dark, *reduce_motion) = (*now_dark, *now_reduced);
                }
            }
            ClientMessage::Ack(_) => {}
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        Ok(ClientMessage::Control(self.hello.clone()).to_bytes(self.epoch)?)
    }
}

impl Client {
    /// Starts to write on a thread of its own.
    pub fn new(id: u64, stream: UnixStream, greeting: Greeting) -> Result<Arc<Self>> {
        let (out, queue) = sync_channel(QUEUE);
        let writer = stream.try_clone()?;
        let client = Arc::new(Self {
            id,
            out,
            stream,
            greeting: Mutex::new(greeting),
            way: Mutex::new(Way::Here),
            questions: AtomicUsize::new(0),
            is_closed: AtomicBool::new(false),
        });
        let of = client.clone();
        thread::Builder::new()
            .name("yebisu-write".to_owned())
            .spawn(move || {
                write_all(writer, &queue);
                of.cut();
            })?;
        Ok(client)
    }

    /// Waits while the client is behind.
    pub fn send_bytes(&self, bytes: Vec<u8>) {
        let _ = self.out.send(Out::Bytes(bytes));
    }

    pub fn send(&self, control: &HostControl) {
        // `CONTROL` is taken in any epoch.
        if let Ok(bytes) = control.to_bytes(self.greeting().epoch) {
            self.send_bytes(bytes);
        }
    }

    pub fn answer(&self, id: u32, answer: GalleryAnswer) {
        self.send(&HostControl::Gallery { id, answer });
    }

    /// The gallery works on a question, or has answered it.
    pub fn count_question(&self, is_open: bool) {
        if is_open {
            self.questions.fetch_add(1, Ordering::Relaxed);
        } else {
            self.questions.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Ends the connection once the gallery has answered: what it does can end
    /// the window, and then the answer still has to come over this connection.
    pub fn close_after_answers(&self) {
        let start = Instant::now();
        while self.questions.load(Ordering::Relaxed) > 0
            && !self.is_closed()
            && start.elapsed() < ANSWER_TIME
        {
            thread::sleep(Duration::from_millis(20));
        }
        self.close();
    }

    /// Ends the connection after everything that was said.
    pub fn close(&self) {
        let _ = self.out.send(Out::End);
    }

    /// Ends the connection at once.
    pub fn cut(&self) {
        self.is_closed.store(true, Ordering::Relaxed);
        let _ = self.stream.shutdown(Shutdown::Both);
        // Wakes the writer. If the queue is full it is awake, and its next write
        // fails.
        let _ = self.out.try_send(Out::End);
        if let Way::Window(window) = self.way() {
            let _ = window.shutdown(Shutdown::Both);
        }
    }

    pub fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::Relaxed)
    }

    pub fn greeting(&self) -> Greeting {
        lock(&self.greeting).clone()
    }

    pub fn heard(&self, message: &ClientMessage, epoch: u32) {
        lock(&self.greeting).update(message, epoch);
    }

    pub fn way(&self) -> Way {
        lock(&self.way).clone()
    }

    /// Leads the client's messages to a window, which hears the hello of now
    /// first. No message can slip in between.
    pub fn lead_to(&self, window: &Arc<UnixStream>) -> Result<()> {
        let mut way = lock(&self.way);
        (&**window).write_all(&self.greeting().to_bytes()?)?;
        *way = Way::Window(window.clone());
        drop(way);
        // It may have been cut meanwhile, without knowing of this window.
        if self.is_closed() {
            self.cut();
        }
        Ok(())
    }

    pub fn lead_here(&self) {
        *lock(&self.way) = Way::Here;
    }
}

fn write_all(mut stream: UnixStream, queue: &Receiver<Out>) {
    while let Ok(Out::Bytes(bytes)) = queue.recv() {
        if stream.write_all(&bytes).is_err() {
            break;
        }
    }
}
