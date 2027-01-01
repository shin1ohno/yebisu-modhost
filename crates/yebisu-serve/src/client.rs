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

use crate::{Result, picture::Memory, sign::Sign};

/// Messages on their way to the client. A full queue slows the window down,
/// which sends only a few pictures ahead anyway.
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

struct Route {
    way: Way,
    /// The client got a picture in this epoch that no window of now sent. So the
    /// numbers of its frames are used, and a window would use them again.
    has_picture: bool,
    /// Epoch and number of the last picture that the client took.
    acknowledged: Option<(u32, u32)>,
    /// A picture without a window, which the client does not know yet.
    memory: Option<Memory>,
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
    route: Mutex<Route>,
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
    /// Starts to write on a thread of its own, which gives `sign` of every part
    /// that the client takes.
    pub fn new(id: u64, stream: UnixStream, greeting: Greeting, sign: Sign) -> Result<Arc<Self>> {
        let (out, queue) = sync_channel(QUEUE);
        let writer = stream.try_clone()?;
        let client = Arc::new(Self {
            id,
            out,
            stream,
            greeting: Mutex::new(greeting),
            route: Mutex::new(Route {
                way: Way::Here,
                has_picture: false,
                acknowledged: None,
                memory: None,
            }),
            questions: AtomicUsize::new(0),
            is_closed: AtomicBool::new(false),
        });
        let of = client.clone();
        thread::Builder::new()
            .name("yebisu-write".to_owned())
            .spawn(move || {
                write_all(writer, queue, &sign);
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
        let mut greeting = lock(&self.greeting);
        let before = greeting.epoch;
        greeting.update(message, epoch);
        let has_begun = greeting.epoch != before;
        drop(greeting);
        let mut route = lock(&self.route);
        if has_begun {
            route.has_picture = false;
            // Nobody waits for the picture of an epoch that is over.
            if let Some(memory) = &mut route.memory {
                memory.frame = None;
            }
        }
        if let ClientMessage::Ack(frame) = message {
            route.acknowledged = route.acknowledged.max(Some((epoch, *frame)));
        }
        self.tell_of_memory(&mut route);
    }

    /// Says that the windows are closed once the client has their last picture: then
    /// the picture stays on its screen and does not look live. Before, it would drop
    /// the picture with the window.
    fn tell_of_memory(&self, route: &mut Route) {
        let acknowledged = route.acknowledged;
        let seen = route.memory.take_if(|it| it.frame <= acknowledged);
        for win in seen.into_iter().flat_map(|memory| memory.windows) {
            self.send(&HostControl::Closed { win });
        }
    }

    pub fn way(&self) -> Way {
        lock(&self.route).way.clone()
    }

    pub fn has_picture(&self) -> bool {
        lock(&self.route).has_picture
    }

    /// The window sent something that counts, and may end before the client.
    pub fn got_picture(&self) {
        lock(&self.route).has_picture = true;
    }

    /// Shows a picture of ours, unless a window has taken over.
    pub fn show(&self, picture: impl FnOnce(&Greeting) -> Option<(Vec<u8>, Memory)>) {
        let mut route = lock(&self.route);
        if !matches!(route.way, Way::Here) || route.has_picture {
            return;
        }
        if let Some((bytes, memory)) = picture(&self.greeting()) {
            route.has_picture = true;
            route.memory = Some(memory);
            self.send_bytes(bytes);
        }
    }

    /// Leads the client's messages to a window, which hears the hello of now
    /// first. No message can slip in between. Returns whether it did: not if the
    /// client has a picture that is not this window's.
    pub fn lead_to(&self, window: &Arc<UnixStream>) -> Result<bool> {
        let mut route = lock(&self.route);
        if route.has_picture {
            return Ok(false);
        }
        (&**window).write_all(&self.greeting().to_bytes()?)?;
        route.way = Way::Window(window.clone());
        drop(route);
        // It may have been cut meanwhile, without knowing of this window.
        if self.is_closed() {
            self.cut();
        }
        Ok(true)
    }

    /// The window hung up and left the client with this.
    pub fn lead_here(&self, memory: Memory) {
        let mut route = lock(&self.route);
        route.way = Way::Here;
        route.memory = Some(memory);
        self.tell_of_memory(&mut route);
    }
}

/// Takes the queue along, so that nobody waits for room in it after the end.
fn write_all(mut stream: UnixStream, queue: Receiver<Out>, sign: &Sign) {
    while let Ok(Out::Bytes(bytes)) = queue.recv() {
        if sign.write_all(&mut stream, &bytes).is_err() {
            break;
        }
    }
}
