//! The link of yebisu itself, `yebisu-scene-client`, over the real `attach`. What
//! the other tests check with a client of their own must also hold for the one on
//! the iPad: it dials again by itself, and nothing the host does looks to it like a
//! fault that waits for the person.

mod support;

use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use support::{
    Host,
    client::{STEP, Test},
};
use yebisu_scene_client::{Client, Event, Fault, Halves, Link, Screen, Status, Timing};
use yebisu_scene_wire::{ClientControl, GalleryAnswer, GalleryAsk, HostControl, Viewport};

/// The stand-in. `yebisu-window` of the test host is a script that runs it.
#[test]
#[ignore = "is a program of the other tests"]
fn window_program() {
    if std::env::var_os("YEBISU_REMOTE").is_some()
        && let Err(error) = support::window::run()
    {
        eprintln!("the stand-in failed: {error}");
        std::process::exit(9);
    }
}

struct Ipad {
    link: Link,
    screen: Screen,
    status: Status,
    events: Vec<Event>,
    /// Why each connection ended, as the person was told.
    faults: Vec<Fault>,
    dials: Arc<AtomicUsize>,
    asked: u32,
}

impl Ipad {
    fn new(host: &Host) -> Test<Self> {
        let dials = Arc::new(AtomicUsize::new(0));
        let count = dials.clone();
        let mut command = host.command(&["attach", "--proto", "2"]);
        // As over SSH: one stream for both directions.
        let dial = move || {
            count.fetch_add(1, Ordering::SeqCst);
            let (ours, theirs) = UnixStream::pair().map_err(|_| Fault::Unreachable)?;
            let output = theirs.try_clone().map_err(|_| Fault::Unreachable)?;
            let mut child = command
                .stdin(Stdio::from(OwnedFd::from(theirs)))
                .stdout(Stdio::from(OwnedFd::from(output)))
                .spawn()
                .map_err(|_| Fault::NotInstalled)?;
            // Only the child may hold the other end, or its end is never seen.
            command.stdin(Stdio::null()).stdout(Stdio::null());
            Halves::from_stream(ours, move || {
                let _ = child.wait();
                None
            })
            .map_err(|_| Fault::Unreachable)
        };
        let client = Client {
            version: "test".to_owned(),
            locale: "ja-JP".to_owned(),
            viewport: Viewport {
                width: 1194,
                height: 834,
                scale: 1.0,
            },
            dark: true,
            reduce_motion: false,
        };
        Ok(Self {
            link: Link::start(client, dial, Timing::default())?,
            screen: Screen::default(),
            status: Status::Connecting,
            events: Vec::new(),
            faults: Vec::new(),
            dials,
            asked: 0,
        })
    }

    fn step(&mut self) {
        let news = self.link.take();
        // One loss is told twice: at once, and again when it is known why.
        let was_told = matches!(self.status, Status::Waiting { .. } | Status::Failed(_));
        self.status = news.status;
        if let Status::Waiting { fault, .. } | Status::Failed(fault) = news.status
            && !was_told
        {
            self.faults.push(fault);
        }
        self.events.extend(self.screen.update(news));
        for shown in self.screen.layers() {
            shown.painted();
        }
    }

    fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) -> Test {
        let start = Instant::now();
        while !is(self) {
            if start.elapsed() > STEP {
                let state = (self.status, self.texts(), &self.faults);
                return Err(format!("not in time: {what}: {state:?}").into());
            }
            thread::sleep(Duration::from_millis(10));
            self.step();
        }
        Ok(())
    }

    fn texts(&self) -> Vec<String> {
        let layers = self.screen.layers().iter();
        let lines = layers.flat_map(|shown| shown.notes().lines.iter());
        lines.map(|line| line.text.clone()).collect()
    }

    /// A picture of the connection that stands now, with this text.
    fn is_live_with(&self, text: &str) -> bool {
        self.screen.is_live() && self.texts().iter().any(|line| line.contains(text))
    }

    fn dials(&self) -> usize {
        self.dials.load(Ordering::SeqCst)
    }

    fn tap(&mut self, text: &str) -> Test {
        let shown = self.screen.front().ok_or("no picture")?;
        let mut lines = shown.notes().lines.iter();
        let line = lines.find(|line| line.text.contains(text));
        let area = line.ok_or("no such text")?.area;
        let win = shown.window();
        let (x, y) = (f32::from(area.x) + 5.0, f32::from(area.y) + 5.0);
        let (button, mods) = Default::default();
        let clicks = 1;
        let uplink = shown.uplink();
        uplink.send(ClientControl::Press {
            win,
            x,
            y,
            button,
            clicks,
            mods,
        })?;
        uplink.send(ClientControl::Release {
            win,
            x,
            y,
            button,
            clicks,
            mods,
        })?;
        Ok(())
    }

    fn ask(&mut self, ask: GalleryAsk) -> Test<GalleryAnswer> {
        self.asked += 1;
        let id = self.asked;
        self.until("a connection", |ipad| ipad.link.uplink().is_some())?;
        let uplink = self.link.uplink().ok_or("no connection")?;
        uplink.send(ClientControl::Gallery { id, ask })?;
        let answer = |ipad: &Self| {
            ipad.events.iter().find_map(|event| match &event.control {
                HostControl::Gallery { id: of, answer } if *of == id => match answer {
                    GalleryAnswer::Progress { .. } => None,
                    answer => Some(answer.clone()),
                },
                _ => None,
            })
        };
        self.until("an answer", |ipad| answer(ipad).is_some())?;
        answer(self).ok_or_else(|| "no answer".into())
    }
}

#[test]
fn yebisu_dials_again_when_the_window_was_ended_and_keeps_its_picture() -> Test {
    let mut host = Host::new()?;
    let key = host.publish(
        "mods",
        "me/notes",
        &[
            ("mods/notes/main.js", "export default 1"),
            (
                "mods/notes/mod.json",
                "{\"place\": \"none\", \"overlay\": {}}",
            ),
        ],
    )?;
    let mut ipad = Ipad::new(&host)?;
    ipad.until("a picture", |ipad| ipad.is_live_with("layout main: 0 taps"))?;
    ipad.tap("layout main")?;
    ipad.until("the tap", |ipad| ipad.is_live_with("layout main: 1 taps"))?;

    let ask = GalleryAsk::Install { key: key.clone() };
    let GalleryAnswer::Approval { facts, .. } = ipad.ask(ask)? else {
        return Err("it did not ask".into());
    };
    let hash = facts.hash;
    let approve = GalleryAsk::Approve {
        key: key.clone(),
        hash,
    };
    assert!(matches!(ipad.ask(approve)?, GalleryAnswer::Done { .. }));
    let open = GalleryAsk::Open {
        key: key.clone(),
        way: 0,
    };
    assert!(matches!(ipad.ask(open)?, GalleryAnswer::Done { .. }));
    ipad.until("the dialog", |ipad| ipad.is_live_with("dialog notes"))?;
    assert_eq!((ipad.dials(), ipad.faults.as_slice()), (1, [].as_slice()));

    // Removing ends the window. The answer comes, the last picture stays on the
    // screen, and the link comes back without the person.
    let removed = ipad.ask(GalleryAsk::Remove { key })?;
    assert!(matches!(removed, GalleryAnswer::Done { .. }), "{removed:?}");
    assert!(!ipad.texts().is_empty());
    ipad.until("the new window", |ipad| {
        ipad.is_live_with("layout main: 0 taps")
    })?;
    assert_eq!(
        (ipad.dials(), ipad.faults.as_slice()),
        (2, [Fault::Closed].as_slice())
    );

    // The same when it crashes.
    ipad.tap("crash")?;
    ipad.until("the end", |ipad| ipad.dials() == 3)?;
    ipad.until("another window", |ipad| {
        ipad.is_live_with("layout main: 0 taps")
    })?;
    ipad.tap("layout main")?;
    ipad.until("its tap", |ipad| ipad.is_live_with("layout main: 1 taps"))?;
    assert_eq!(ipad.dials(), 3);
    assert_eq!(ipad.faults, [Fault::Closed, Fault::Closed]);
    Ok(())
}

/// While the window starts again its last picture is a memory: dimmed and without
/// input. The new one takes its place without the person.
#[test]
fn a_picture_without_a_window_does_not_look_live() -> Test {
    let host = Host::new()?;
    let mut ipad = Ipad::new(&host)?;
    ipad.until("a picture", |ipad| ipad.is_live_with("layout main: 0 taps"))?;
    host.slow_down()?;
    let is_memory = |ipad: &Ipad| {
        let has_picture = ipad.texts().iter().any(|line| line.contains("layout main"));
        let has_window = !ipad.screen.windows().is_empty();
        ipad.status == Status::Online && has_picture && !ipad.screen.is_live() && !has_window
    };
    ipad.tap("crash")?;
    ipad.until("the memory", is_memory)?;
    assert_eq!(ipad.dials(), 1);

    // One that comes meanwhile gets the same picture, and the same word about it.
    let mut other = Ipad::new(&host)?;
    other.until("the memory", is_memory)?;
    assert_eq!(other.dials(), 1);
    other.until("the new window", |ipad| {
        ipad.is_live_with("layout main: 0 taps")
    })?;
    assert_eq!((other.dials(), other.faults), (2, vec![Fault::Closed]));
    Ok(())
}

#[test]
fn a_second_ipad_takes_over_and_the_first_one_waits_for_its_person() -> Test {
    let host = Host::new()?;
    let mut first = Ipad::new(&host)?;
    first.until("a picture", |ipad| ipad.is_live_with("layout main"))?;
    let mut second = Ipad::new(&host)?;
    second.until("a picture", |ipad| ipad.is_live_with("layout main"))?;
    let is_dismissed = |ipad: &Ipad| ipad.status == Status::Failed(Fault::Dismissed);
    first.until("the end", is_dismissed)?;
    thread::sleep(Duration::from_millis(1500));
    first.step();
    second.step();
    assert_eq!((first.dials(), second.dials()), (1, 1));
    assert!(second.is_live_with("layout main") && second.faults.is_empty());
    // Unless the person wants it back.
    first.link.retry();
    first.until("a picture", |ipad| {
        ipad.dials() == 2 && ipad.is_live_with("layout main")
    })?;
    second.until("the end", is_dismissed)
}
