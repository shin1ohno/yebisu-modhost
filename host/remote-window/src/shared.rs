//! What the windows have in common: the client, the order of the windows, and
//! the two loops of the main thread that bring input in and pictures out.
//!
//! Who looks at a window decides what the app believes. Without a client the
//! windows are like those of a desktop where the person works in another app:
//! inactive, so nothing is marked as seen and mods notify, but not hidden, so
//! mods go on looking for what they notify about. They are painted once a second
//! at most, only as far as the app itself: no picture is made of it.

use std::{
    cell::{Cell, RefCell},
    pin::{Pin, pin},
    rc::{Rc, Weak},
    task::{Context, Poll},
    time::{Duration, Instant},
};

use futures::future::select;
use gpui::{
    AnyWindowHandle, BackgroundExecutor, Bounds, DisplayId, ForegroundExecutor, Pixels,
    PlatformDisplay, Point, Size, SystemNotificationResponse, WindowAppearance, px, size,
};
use yebisu_scene_wire::{ClientControl, HostControl, Viewport};

use crate::{
    input,
    link::{Client, Event, Link, What},
    outbox::Shot,
    pickers::Pickers,
    window::Inner,
};

/// The shortest time between two pictures of a window.
pub(crate) const FRAME: Duration = Duration::from_millis(16);
/// The same while nobody looks. Mods find out about things when they are painted.
pub(crate) const IDLE_FRAME: Duration = Duration::from_secs(1);
/// How long the main thread waits for a tool, see [`Shared::show`].
const TOOL_TIME: Duration = Duration::from_millis(250);
/// Events taken in a row before others on the main thread get their turn.
const EVENTS_IN_A_ROW: usize = 64;
/// Until a client says how large it is: an iPad Pro of 13 inches.
const FIRST_VIEWPORT: Viewport = Viewport {
    width: 2732,
    height: 2048,
    scale: 2.0,
};

type Answered = Box<dyn FnMut(SystemNotificationResponse)>;

pub(crate) struct Shared {
    pub link: Link,
    pub pickers: Pickers,
    pub on_notification: RefCell<Option<Answered>>,
    /// Bottom to top.
    windows: RefCell<Vec<Weak<Inner>>>,
    client: Cell<Option<Client>>,
    /// The client is on a screen. It says so for all windows at once, those that
    /// open or come to the front later too.
    is_looking: Cell<bool>,
    /// Stays when the client leaves: windows keep their size.
    viewport: Cell<Viewport>,
    dark: Cell<bool>,
    cursor: RefCell<String>,
    last_window: Cell<u32>,
    /// A window opened or closed since the windows were last arranged.
    rearranged: Cell<bool>,
    wake: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

impl Shared {
    pub fn new(link: Link) -> Self {
        let pickers = Pickers::new(link.outbox.clone());
        Self {
            link,
            pickers,
            on_notification: RefCell::default(),
            windows: RefCell::default(),
            client: Cell::default(),
            is_looking: Cell::new(true),
            viewport: Cell::new(FIRST_VIEWPORT),
            dark: Cell::new(true),
            cursor: RefCell::default(),
            last_window: Cell::default(),
            rearranged: Cell::default(),
            wake: async_channel::bounded(1),
        }
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport.get()
    }

    /// The client's size in logical points.
    pub fn size(&self) -> Size<Pixels> {
        let Viewport {
            width,
            height,
            scale,
        } = self.viewport.get();
        size(px(f32::from(width) / scale), px(f32::from(height) / scale))
    }

    pub fn appearance(&self) -> WindowAppearance {
        if self.dark.get() {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        }
    }

    pub fn display(&self) -> Rc<dyn PlatformDisplay> {
        Rc::new(Display(Bounds {
            origin: Point::default(),
            size: self.size(),
        }))
    }

    /// The attached link; 0 when there is none.
    pub fn link_id(&self) -> u64 {
        self.client.get().map_or(0, |client| client.link)
    }

    pub fn is_attached(&self) -> bool {
        self.client.get().is_some()
    }

    pub fn post(&self, control: HostControl) {
        self.link.outbox.post(control);
    }

    /// Sends a picture. A tool may ask the app something right after, and takes
    /// the picture on its screen for the answer's; so with a tool, and only
    /// then, the main thread waits until the picture has left.
    pub fn show(&self, shot: Shot) {
        let outbox = &self.link.outbox;
        outbox.show(self.link_id(), shot);
        if self.client.get().is_some_and(|client| client.is_tool) {
            outbox.flush(self.link_id(), TOOL_TIME);
        }
    }

    pub fn set_cursor(&self, style: String) {
        if *self.cursor.borrow() != style {
            self.post(HostControl::Cursor {
                style: style.clone(),
            });
            *self.cursor.borrow_mut() = style;
        }
    }

    /// Asks for a round of [`paint`](Self::paint).
    pub fn wake(&self) {
        let _ = self.wake.0.try_send(());
    }

    pub fn windows(&self) -> Vec<Rc<Inner>> {
        let windows = self.windows.borrow();
        windows.iter().filter_map(Weak::upgrade).collect()
    }

    /// The topmost window; everything else is behind it.
    fn front(&self) -> Option<Rc<Inner>> {
        self.windows().pop()
    }

    /// The window that fills the client: the newest of the ordinary ones.
    pub fn main(&self) -> Option<Rc<Inner>> {
        let windows = self.windows().into_iter();
        windows.rev().find(|window| window.fills)
    }

    pub fn window(&self, id: u32) -> Option<Rc<Inner>> {
        if id == crate::debug::FRONT {
            return self.front();
        }
        self.windows().into_iter().find(|window| window.id == id)
    }

    pub fn active_window(&self) -> Option<AnyWindowHandle> {
        let front = self.front().filter(|front| front.active.get())?;
        Some(front.handle)
    }

    pub fn next_window(&self) -> u32 {
        self.last_window.set(self.last_window.get() + 1);
        self.last_window.get()
    }

    /// A window opened on top of the others.
    pub fn opened(&self, window: &Rc<Inner>) {
        self.windows.borrow_mut().push(Rc::downgrade(window));
        self.arrange_later();
    }

    /// `window` is being dropped, so it cannot be upgraded any more.
    pub fn closed(&self, window: u32) {
        self.windows
            .borrow_mut()
            .retain(|window| window.strong_count() > 0);
        self.link.outbox.close_window(window);
        self.arrange_later();
    }

    /// GPUI opens and closes windows in the middle of an update, and must not
    /// be called back from there.
    fn arrange_later(&self) {
        self.rearranged.set(true);
        self.wake();
    }

    /// Tells every window whether it is seen and whether it has the keyboard,
    /// and the client which window is the large one. An ordinary window covers
    /// all windows below it, which are hidden then.
    fn arrange(&self) {
        self.rearranged.set(false);
        let windows = self.windows();
        let main = self.main().map(|main| main.id);
        let first = windows.iter().position(|window| Some(window.id) == main);
        let is_seen = self.is_attached() && self.is_looking.get();
        let front = windows.last().map(|front| front.id);
        // Leaving first, so that two windows never have the keyboard.
        for (at, window) in windows.iter().enumerate() {
            let covered = Some(at) < first;
            let watched = is_seen && !covered;
            if !watched || Some(window.id) != front {
                window.set_active(false);
            }
            if !watched {
                window.set_watched(false);
            }
            if covered {
                window.set_visible(false);
            }
        }
        let first = first.unwrap_or(0);
        for window in windows.iter().skip(first) {
            window.set_visible(true);
            if is_seen {
                window.announce(Some(window.id) == main);
                window.set_watched(true);
                if Some(window.id) == front {
                    window.set_active(true);
                }
            }
        }
    }

    fn handle(self: &Rc<Self>, event: Event) {
        let current = self.link_id();
        match event.what {
            What::Attached(client) => {
                self.attach(client);
                return;
            }
            // Of a client that was replaced meanwhile.
            _ if event.link != current => return,
            _ => {}
        }
        match event.what {
            What::Attached(_) | What::MayPaint => {}
            What::Resized(viewport) => self.resize(viewport),
            What::Finger(finger) => input::finger(self, finger),
            What::Input(control) => self.control(control),
            What::Detached => {
                for window in self.windows() {
                    window.let_go();
                }
                self.client.set(None);
                self.arrange();
            }
        }
    }

    fn attach(&self, client: Client) {
        for window in self.windows() {
            // Another client may have left in the middle of a drag.
            window.let_go();
            window.announced.set(None);
        }
        self.is_looking.set(true);
        self.client.set(Some(client));
        self.set_dark(client.dark);
        self.resize(client.viewport);
        let cursor = self.cursor.take();
        self.set_cursor(cursor);
        self.arrange();
        self.pickers.ask_again();
        for window in self.windows() {
            window.want_picture();
        }
    }

    fn resize(&self, viewport: Viewport) {
        self.viewport.set(viewport);
        for window in self.windows() {
            window.fit();
        }
    }

    fn set_dark(&self, dark: bool) {
        if self.dark.replace(dark) != dark {
            for window in self.windows() {
                window.appearance_changed();
            }
        }
    }

    fn control(self: &Rc<Self>, control: ClientControl) {
        match control {
            ClientControl::Appearance { dark, .. } => self.set_dark(dark),
            ClientControl::Visible { on, .. } => {
                self.is_looking.set(on);
                let windows = self.windows();
                if !on {
                    windows.iter().for_each(|window| window.let_go());
                }
                self.arrange();
                windows.iter().for_each(|window| window.want_picture());
            }
            ClientControl::Picked { id, paths } => self.pickers.picked(id, paths),
            ClientControl::Browse { id, path, offset } => {
                self.pickers.browse(self.link_id(), id, path, offset);
            }
            ClientControl::NotifyOpen { tag } => {
                let callback = self.on_notification.borrow_mut().take();
                if let Some(mut callback) = callback {
                    callback(SystemNotificationResponse {
                        tag: tag.into(),
                        action_id: None,
                    });
                    self.on_notification.borrow_mut().get_or_insert(callback);
                }
            }
            control => input::control(self, control),
        }
    }

    /// Paints every window that asked for it, if the picture would leave at
    /// once or stays here. Returns how long to wait for the first of the ones
    /// that painted a moment ago.
    fn paint(&self) -> Option<Duration> {
        if self.rearranged.get() {
            self.arrange();
        }
        let mut wait: Option<Duration> = None;
        // Only so many pictures may be on their way. The window that has waited
        // longest goes first, or one that moves all the time would take them all.
        let mut windows = self.windows();
        windows.sort_by_key(|window| window.last_frame.get());
        for window in windows {
            if !window.dirty.get() || !window.visible.get() {
                continue;
            }
            let watched = window.watched.get();
            if watched && !self.link.outbox.wants_scene(self.link_id()) {
                // The writer wakes us.
                continue;
            }
            let pause = if watched { FRAME } else { IDLE_FRAME };
            let since = window.last_frame.get().map(|last| last.elapsed());
            match since.and_then(|since| pause.checked_sub(since)) {
                Some(rest) if !rest.is_zero() => {
                    wait = Some(wait.map_or(rest, |wait| wait.min(rest)));
                }
                _ => window.paint(),
            }
        }
        wait
    }
}

#[derive(Debug)]
struct Display(Bounds<Pixels>);

impl PlatformDisplay for Display {
    fn id(&self) -> DisplayId {
        DisplayId::new(1)
    }

    fn uuid(&self) -> anyhow::Result<uuid::Uuid> {
        // Always the same: apps keep window places by it.
        Ok(uuid::Uuid::from_u128(0x7965_6269_7375))
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.0
    }

    fn refresh_interval(&self) -> Option<Duration> {
        Some(FRAME)
    }
}

/// Starts the loops. They run between other tasks of the main thread, never
/// inside an update of the app.
pub(crate) fn run(shared: Rc<Shared>, main: &ForegroundExecutor, background: BackgroundExecutor) {
    let events = shared.link.events.clone();
    let listener = shared.clone();
    main.spawn(async move {
        while let Ok(event) = events.recv().await {
            let mut next = Some(event);
            let mut count = 0;
            while let Some(mut event) = next.take() {
                next = events.try_recv().ok();
                while let Some(follower) = &next
                    && event.absorb(follower)
                {
                    next = events.try_recv().ok();
                }
                listener.handle(event);
                count += 1;
                if count % EVENTS_IN_A_ROW == 0 {
                    listener.wake();
                    Yield(false).await;
                }
            }
            if let Some(wait) = listener.paint() {
                log::trace!("remote window: the next picture waits {wait:?}");
                listener.wake();
            }
        }
    })
    .detach();
    #[cfg(target_os = "macos")]
    {
        let (shared, timer) = (shared.clone(), background.clone());
        main.spawn(async move {
            let mut last = String::new();
            loop {
                let badge = crate::badge::shown();
                if badge != last {
                    shared.post(crate::badge::message(&badge));
                    last = badge;
                }
                timer.timer(crate::badge::LOOK).await;
            }
        })
        .detach();
    }
    main.spawn(async move {
        let wake = shared.wake.1.clone();
        let mut wait: Option<Duration> = None;
        loop {
            // A wait of a second must not hold up a client that attaches.
            let woken = wake.recv();
            match wait {
                Some(wait) => {
                    select(background.timer(wait), pin!(woken)).await;
                }
                None => {
                    if woken.await.is_err() {
                        return;
                    }
                }
            }
            wait = shared.paint();
        }
    })
    .detach();
}

/// Lets other tasks run once.
struct Yield(bool);

impl Future for Yield {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if std::mem::replace(&mut self.0, true) {
            return Poll::Ready(());
        }
        context.waker().wake_by_ref();
        Poll::Pending
    }
}

/// When a window painted last.
pub(crate) type LastFrame = Cell<Option<Instant>>;
