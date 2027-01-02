//! Real sockets, with this test as the main thread.

use std::path::PathBuf;

use serde_json::{Value, json};
use yebisu_scene_wire::{
    Frame, FrameDecoder, Notes, Op, Paint, Rect, ResyncReason, Rgba, Scene, Update,
    limits::MAX_UNACKNOWLEDGED,
};

use super::*;
use crate::outbox::Shot;

type Outcome<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const TIME: Duration = Duration::from_secs(10);
const VIEWPORT: Viewport = Viewport {
    width: 200,
    height: 160,
    scale: 2.0,
};

struct Host {
    link: Link,
    path: PathBuf,
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

impl Host {
    /// Its socket has a folder of its own, as that of `serve`.
    fn new(name: &str) -> Outcome<Self> {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("yebisu-link-{name}-{id}"));
        std::fs::create_dir_all(&folder)?;
        let path = folder.join("socket");
        let link = Link::listen(&path)?;
        Ok(Self { link, path })
    }

    /// What the main thread hears next, apart from permission to paint.
    fn event(&self) -> Outcome<Event> {
        let end = Instant::now() + TIME;
        while Instant::now() < end {
            match self.link.events.try_recv() {
                Ok(event) if event.what != What::MayPaint => return Ok(event),
                Ok(_) => {}
                Err(_) => thread::sleep(Duration::from_millis(1)),
            }
        }
        Err("nothing happened".into())
    }

    fn attached(&self) -> Outcome<Client> {
        match self.event()?.what {
            What::Attached(client) => Ok(client),
            other => Err(format!("not attached: {other:?}").into()),
        }
    }

    fn show(&self, link: u64, shade: u8) {
        let ops = vec![Op {
            clip: yebisu_scene_wire::Area::window(200, 160),
            group: true,
            paint: Paint::Fill {
                rect: Rect::from_edges(0, 0, 9, 9),
                color: Rgba::new(shade, 0, 0, 255),
            },
        }];
        let scene = Scene {
            window: 1,
            width: 200,
            height: 160,
            scale: 2.0,
            ops,
            ..Scene::default()
        };
        let shot = Shot {
            scene: Arc::new(scene),
            notes: Arc::new(Notes::default()),
            after_fling: false,
        };
        self.link.outbox.show(link, shot);
    }
}

struct Peer {
    stream: UnixStream,
    decoder: FrameDecoder,
}

impl Peer {
    fn new(host: &Host) -> Outcome<Self> {
        Self::with_version(host, "1".to_owned(), 1)
    }

    fn with_version(host: &Host, version: String, epoch: u32) -> Outcome<Self> {
        let stream = UnixStream::connect(&host.path)?;
        stream.set_read_timeout(Some(TIME))?;
        let mut decoder = FrameDecoder::new(VIEWPORT)?;
        while decoder.epoch() < epoch {
            decoder.begin(VIEWPORT)?;
        }
        let mut peer = Self { stream, decoder };
        peer.send(ClientControl::Hello {
            version,
            width: 200,
            height: 160,
            scale: 2.0,
            dark: false,
            locale: "ja-JP".to_owned(),
            reduce_motion: false,
        })?;
        Ok(peer)
    }

    fn send(&mut self, control: ClientControl) -> Outcome {
        self.send_message(&ClientMessage::Control(control))
    }

    fn send_message(&mut self, message: &ClientMessage) -> Outcome {
        self.stream
            .write_all(&message.to_bytes(self.decoder.epoch())?)?;
        Ok(())
    }

    fn next(&mut self) -> Outcome<Update> {
        loop {
            let message = read_message(&mut self.stream)?.ok_or("the host hung up")?;
            match self.decoder.apply(&message)? {
                Update::None => {}
                update => return Ok(update),
            }
        }
    }

    fn control(&mut self) -> Outcome<HostControl> {
        match self.next()? {
            Update::Control(control) => Ok(control),
            other => Err(format!("no control message: {other:?}").into()),
        }
    }

    fn frame(&mut self) -> Outcome<Frame> {
        loop {
            if let Update::Frame(frame) = self.next()? {
                return Ok(frame);
            }
        }
    }

    fn is_hung_up(&mut self) -> bool {
        let mut rest = Vec::new();
        self.stream.read_to_end(&mut rest).is_ok()
    }
}

fn announce(host: &Host, client: Client) {
    host.link.outbox.set_main(client.link, 1);
    host.link.outbox.post(HostControl::Window {
        win: 1,
        title: "Herdr".to_owned(),
        main: true,
    });
}

#[test]
fn a_client_attaches_paints_and_leaves() -> Outcome {
    let host = Host::new("attach")?;
    let mode = std::fs::metadata(&host.path)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    // The epoch is the client's choice.
    let mut peer = Peer::with_version(&host, "1".to_owned(), 5)?;
    let client = host.attached()?;
    assert_eq!((client.viewport, client.dark), (VIEWPORT, false));
    assert!(matches!(
        peer.control()?,
        HostControl::Hello { wire: 1, .. }
    ));
    announce(&host, client);
    host.show(client.link, 1);
    assert!(matches!(
        peer.control()?,
        HostControl::Window { win: 1, .. }
    ));
    let frame = peer.frame()?;
    assert_eq!((frame.id, frame.scene.ops.len()), (1, 1));

    // A few on their way, then only the newest once there is room.
    let most = MAX_UNACKNOWLEDGED as u8;
    for shade in 2..=most + 3 {
        host.show(client.link, shade);
        thread::sleep(Duration::from_millis(20));
    }
    for id in 2..=u32::from(most) {
        assert_eq!(peer.frame()?.id, id);
    }
    peer.send_message(&ClientMessage::Ack(most.into()))?;
    let frame = peer.frame()?;
    let red = |frame: &Frame| match frame.scene.ops.first().map(|op| op.paint) {
        Some(Paint::Fill { color, .. }) => color.r,
        _ => 0,
    };
    assert_eq!((frame.id, red(&frame)), (u32::from(most) + 1, most + 3));

    peer.send(ClientControl::Ping { n: 9 })?;
    assert_eq!(peer.control()?, HostControl::Pong { n: 9 });
    let commit = ClientControl::Commit {
        win: 1,
        text: "漢".to_owned(),
    };
    peer.send(commit.clone())?;
    assert_eq!(host.event()?.what, What::Input(commit));
    drop(peer);
    assert_eq!(host.event()?.what, What::Detached);
    assert!(!host.link.outbox.is_attached());
    Ok(())
}

#[test]
fn a_new_size_and_a_new_start() -> Outcome {
    let host = Host::new("resize")?;
    let mut peer = Peer::new(&host)?;
    let client = host.attached()?;
    announce(&host, client);
    host.show(client.link, 1);
    assert_eq!(peer.frame()?.id, 1);
    // It lost its state: the same picture under a new epoch.
    let resync = peer.decoder.resync(ResyncReason::LostState)?;
    peer.stream.write_all(&resync)?;
    assert_eq!((peer.frame()?.id, peer.decoder.epoch()), (1, 2));
    let turned = Viewport {
        width: 160,
        height: 200,
        scale: 2.0,
    };
    peer.decoder.begin(turned)?;
    peer.send(ClientControl::Resize {
        width: 160,
        height: 200,
        scale: 2.0,
    })?;
    assert_eq!(host.event()?.what, What::Resized(turned));
    // An epoch that does not go on is refused, but the link lives.
    let old = ClientMessage::Resync(ResyncReason::BadMessage).to_bytes(3)?;
    peer.stream.write_all(&old)?;
    peer.send(ClientControl::Ping { n: 1 })?;
    assert!(matches!(
        peer.next()?,
        Update::Control(HostControl::Pong { n: 1 })
    ));
    Ok(())
}

#[test]
fn the_newest_client_wins() -> Outcome {
    let host = Host::new("newest")?;
    let mut first = Peer::new(&host)?;
    let old = host.attached()?;
    assert!(matches!(first.control()?, HostControl::Hello { .. }));
    let mut second = Peer::new(&host)?;
    let new = host.attached()?;
    assert!(new.link > old.link);
    assert!(matches!(first.control()?, HostControl::Error { .. }));
    assert!(first.is_hung_up());
    assert!(matches!(second.control()?, HostControl::Hello { .. }));
    second.send(ClientControl::Leave { win: 1 })?;
    // The first one's end is no news.
    let event = host.event()?;
    assert_eq!(event.link, new.link);
    assert_eq!(event.what, What::Input(ClientControl::Leave { win: 1 }));
    Ok(())
}

/// A socket whose path is as long as the system lets it be.
#[test]
fn a_long_path_is_no_reason_not_to_listen() -> Outcome {
    let most = if cfg!(target_os = "macos") { 103 } else { 107 };
    let id = std::process::id();
    let mut folder = std::env::temp_dir().join(format!("yebisu-link-{id}-"));
    let name = "window.sock";
    let missing = most - folder.as_os_str().len() - "/".len() - name.len();
    folder.as_mut_os_string().push("x".repeat(missing));
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(name);
    assert_eq!(path.as_os_str().len(), most);
    let host = Host {
        link: Link::listen(&path)?,
        path,
    };
    let _peer = Peer::new(&host)?;
    host.attached()?;
    Ok(())
}

#[test]
fn nonsense_ends_the_link_and_nothing_else() -> Outcome {
    let host = Host::new("nonsense")?;
    for bytes in [
        [0xff; 64].as_slice(),
        &[0; 64],
        b"GET / HTTP/1.1\r\n\r\n",
        b"{\"t\":\"down\"}\n",
        b"{\"t\":\"request\",\"what\":\"explode\"}\n",
        b"{]\n",
    ] {
        let mut stream = UnixStream::connect(&host.path)?;
        stream.set_read_timeout(Some(TIME))?;
        let _ = stream.write_all(bytes);
        let _ = stream.shutdown(Shutdown::Write);
        let mut rest = Vec::new();
        // Hung up at once, or reset because it was still sending.
        let _ = stream.read_to_end(&mut rest);
        assert!(rest.is_empty());
    }
    // Three broken messages within a minute.
    let mut peer = Peer::new(&host)?;
    host.attached()?;
    let press = r#"{"t":"press","win":1,"x":1e30,"y":0}"#;
    let mut broken = HostControl::Pong { n: 0 }.to_bytes(1)?;
    broken.truncate(12);
    broken.extend(press.as_bytes());
    broken[0] = u8::try_from(broken.len() - 4)?;
    for _ in 0..2 {
        peer.stream.write_all(&broken)?;
    }
    peer.send(ClientControl::Ping { n: 1 })?;
    assert!(matches!(peer.control()?, HostControl::Hello { .. }));
    assert_eq!(peer.control()?, HostControl::Pong { n: 1 });
    peer.stream.write_all(&broken)?;
    assert!(peer.is_hung_up());
    assert_eq!(host.event()?.what, What::Detached);
    Ok(())
}

/// A hello whose length starts with `{` is still a hello.
#[test]
fn the_first_byte_alone_does_not_decide() -> Outcome {
    let host = Host::new("brace")?;
    let hello = |version: String| -> Outcome<Vec<u8>> {
        let hello = ClientControl::Hello {
            version,
            width: 200,
            height: 160,
            scale: 2.0,
            dark: true,
            locale: String::new(),
            reduce_motion: false,
        };
        Ok(ClientMessage::Control(hello).to_bytes(1)?)
    };
    let short = hello(String::new())?.len() - 4;
    let pad = (0x17b - short) % 256;
    let bytes = hello("x".repeat(pad))?;
    // Long enough to be compressed otherwise.
    let is_plain = bytes.first() == Some(&b'{');
    let version = if is_plain {
        "x".repeat(pad)
    } else {
        (0_u8..=255)
            .map(|at| char::from(b'!' + at % 90))
            .take(pad)
            .collect()
    };
    let bytes = hello(version.clone())?;
    if bytes.first() == Some(&b'{') {
        // On macOS one that has already left is not heard any more.
        let _peer = Peer::with_version(&host, version, 1)?;
        assert_eq!(host.attached()?.viewport, VIEWPORT);
    }
    Ok(())
}

fn ask(host: &Host, request: &Value) -> Outcome<UnixStream> {
    let mut stream = UnixStream::connect(&host.path)?;
    stream.set_read_timeout(Some(TIME))?;
    writeln!(stream, "{request}")?;
    Ok(stream)
}

#[test]
fn a_file_of_the_host_reaches_the_client() -> Outcome {
    let host = Host::new("fetch")?;
    let mut peer = Peer::new(&host)?;
    host.attached()?;
    assert!(matches!(peer.control()?, HostControl::Hello { .. }));
    let path = host.path.with_extension("txt");
    std::fs::write(&path, "abc")?;
    peer.send(ClientControl::Fetch {
        id: 4,
        path: path.to_string_lossy().into_owned(),
        offset: 1,
    })?;
    let content = peer.control()?;
    std::fs::remove_file(&path)?;
    let expected = HostControl::Content {
        id: 4,
        offset: 1,
        total: 3,
        data: "YmM=".to_owned(),
        error: String::new(),
    };
    assert_eq!(content, expected);
    Ok(())
}

fn answer(mut stream: UnixStream) -> Outcome<Value> {
    let mut text = String::new();
    stream.read_to_string(&mut text)?;
    Ok(serde_json::from_str(&text)?)
}

#[test]
fn programs_of_the_host_reach_the_client() -> Outcome {
    let host = Host::new("requests")?;
    let open = json!({"t": "request", "what": "open", "target": "https://a/"});
    let copy = json!({"t": "request", "what": "copy", "text": "copied"});
    let paste = json!({"t": "request", "what": "paste"});
    for request in [&open, &copy, &paste] {
        assert_eq!(answer(ask(&host, request)?)?, json!({"ok": false}));
    }
    let mut peer = Peer::new(&host)?;
    host.attached()?;
    assert!(matches!(peer.control()?, HostControl::Hello { .. }));
    assert_eq!(answer(ask(&host, &open)?)?, json!({"ok": true}));
    let url = "https://a/".to_owned();
    assert_eq!(peer.control()?, HostControl::OpenUrl { url });
    let file = json!({"t": "request", "what": "open", "target": "/etc", "reveal": true});
    assert_eq!(answer(ask(&host, &file)?)?, json!({"ok": true}));
    let path = "/etc".to_owned();
    assert_eq!(
        peer.control()?,
        HostControl::OpenFile { path, reveal: true }
    );
    let notify = json!({"t": "request", "what": "notify", "title": "Built", "tag": "7"});
    assert_eq!(answer(ask(&host, &notify)?)?, json!({"ok": true}));
    assert!(matches!(peer.control()?, HostControl::Notify { tag, .. } if tag == "7"));
    let sound = json!({"t": "request", "what": "sound", "name": "done"});
    assert_eq!(answer(ask(&host, &sound)?)?, json!({"ok": true}));
    assert!(matches!(peer.control()?, HostControl::Sound { name } if name == "done"));

    // A sound that is over, and one whose player is stopped.
    let sound = json!({"t": "request", "what": "sound", "name": "/a.wav", "seconds": 0.05});
    assert_eq!(answer(ask(&host, &sound)?)?, json!({"ok": true}));
    assert!(matches!(peer.control()?, HostControl::Sound { name } if name == "/a.wav"));
    let sound = json!({"t": "request", "what": "sound", "name": "/b.wav", "seconds": 60});
    let playing = ask(&host, &sound)?;
    assert!(matches!(peer.control()?, HostControl::Sound { name } if name == "/b.wav"));
    drop(playing);
    assert!(matches!(peer.control()?, HostControl::SoundEnd { name } if name == "/b.wav"));

    // X11's other clipboard never leaves the host.
    let select = json!({"t": "request", "what": "copy", "text": "marked", "primary": true});
    assert_eq!(answer(ask(&host, &select)?)?, json!({"ok": true}));
    let marked = json!({"t": "request", "what": "paste", "primary": true});
    assert_eq!(
        answer(ask(&host, &marked)?)?,
        json!({"ok": true, "text": "marked"})
    );

    // Copying also reaches the app, which reads its clipboard at once.
    assert_eq!(answer(ask(&host, &copy)?)?, json!({"ok": true}));
    assert!(matches!(peer.control()?, HostControl::ClipboardWrite { text } if text == "copied"));
    let kept = || host.link.requests.clipboard().and_then(|item| item.text());
    assert_eq!(kept().as_deref(), Some("copied"));

    // More than a message holds comes as a file, which the client fetches.
    let long = "漢\n".repeat(20_000);
    let request = json!({"t": "request", "what": "copy", "text": long});
    assert_eq!(answer(ask(&host, &request)?)?, json!({"ok": true}));
    let HostControl::ClipboardFile { path, mime } = peer.control()? else {
        return Err("no file".into());
    };
    assert_eq!(
        (std::fs::read_to_string(&path)?, mime.as_str()),
        (long, "text/plain")
    );
    std::fs::remove_file(path)?;

    // A picture reaches both as well.
    let path = host.path.with_extension("png");
    std::fs::write(&path, "x")?;
    let file = json!({"t": "request", "what": "copy_file", "path": path, "mime": "image/png"});
    assert_eq!(answer(ask(&host, &file)?)?, json!({"ok": true}));
    assert!(
        matches!(peer.control()?, HostControl::ClipboardFile { mime, .. } if mime == "image/png")
    );
    std::fs::remove_file(&path)?;
    let item = host.link.requests.clipboard().ok_or("nothing copied")?;
    assert!(matches!(item.entries(), [gpui::ClipboardEntry::Image(_)]));

    // The person agrees, refuses, or leaves.
    for text in [Some("from the iPad".to_owned()), None] {
        let asked = ask(&host, &paste)?;
        let HostControl::ClipboardRead { id } = peer.control()? else {
            return Err("not asked".into());
        };
        let expected = match &text {
            Some(text) => json!({"ok": true, "text": text}),
            None => json!({"ok": true}),
        };
        peer.send(ClientControl::Clipboard { id, text })?;
        assert_eq!(answer(asked)?, expected);
        assert_eq!(kept().as_deref(), Some("from the iPad"));
    }
    let asked = ask(&host, &paste)?;
    assert!(matches!(peer.control()?, HostControl::ClipboardRead { .. }));
    drop(peer);
    assert_eq!(answer(asked)?, json!({"ok": false}));
    Ok(())
}

#[test]
fn a_tool_speaks_lines() -> Outcome {
    let host = Host::new("lines")?;
    let mut stream = UnixStream::connect(&host.path)?;
    stream.set_read_timeout(Some(TIME))?;
    stream
        .write_all(b"{\"t\":\"size\",\"w\":100,\"h\":80,\"s\":2,\"dark\":true,\"notes\":true}\n")?;
    let client = host.attached()?;
    // Sizes below 200 points are a mistake of the tool.
    assert_eq!((client.viewport.width, client.dark), (400, true));
    stream.write_all(b"{\"t\":\"down\",\"x\":1,\"y\":2}\nnonsense\n{\"t\":\"ping\",\"n\":3}\n")?;
    assert!(matches!(
        host.event()?.what,
        What::Input(ClientControl::Press { .. })
    ));
    let mut lines = std::io::BufRead::lines(BufReader::new(stream.try_clone()?));
    let mut line = || -> Outcome<Value> {
        let line = lines.next().ok_or("the host hung up")??;
        Ok(serde_json::from_str(&line)?)
    };
    assert_eq!(line()?["t"], "hello");
    assert_eq!(line()?, json!({"t": "pong", "n": 3}));
    stream.write_all(b"{\"t\":\"size\",\"w\":300,\"h\":200,\"s\":2,\"dark\":false}\n")?;
    assert!(matches!(
        host.event()?.what,
        What::Resized(Viewport { width: 600, .. })
    ));
    let what = host.event()?.what;
    assert!(matches!(
        what,
        What::Input(ClientControl::Appearance { dark: false, .. })
    ));
    Ok(())
}

#[test]
fn moves_and_scroll_steps_melt_together() {
    let event = |control| Event {
        link: 1,
        what: What::Input(control),
    };
    let scroll = |y, dy, phase| ClientControl::Scroll {
        win: 1,
        x: 0.0,
        y,
        dx: 1.0,
        dy,
        phase,
        mods: yebisu_scene_wire::Mods::default(),
    };
    let moved = |win, x| ClientControl::Move {
        win,
        x,
        y: 0.0,
        button: None,
        mods: yebisu_scene_wire::Mods::default(),
    };
    use yebisu_scene_wire::Phase::{Began, Moved};
    let mut first = event(scroll(5.0, 2.0, Moved));
    assert!(first.absorb(&event(scroll(6.0, 3.0, Moved))));
    let ClientControl::Scroll { y, dx, dy, .. } = scroll(6.0, 5.0, Moved) else {
        return;
    };
    let sum = ClientControl::Scroll {
        win: 1,
        x: 0.0,
        y,
        dx: dx * 2.0,
        dy,
        phase: Moved,
        mods: yebisu_scene_wire::Mods::default(),
    };
    assert_eq!(first, event(sum));
    assert!(!first.absorb(&event(scroll(6.0, 3.0, Began))));
    let mut first = event(moved(1, 1.0));
    assert!(first.absorb(&event(moved(1, 2.0))));
    assert_eq!(first, event(moved(1, 2.0)));
    assert!(!first.absorb(&event(moved(2, 3.0))));
    assert!(!first.absorb(&event(ClientControl::Leave { win: 1 })));
    let other_link = Event {
        link: 2,
        ..event(moved(1, 3.0))
    };
    assert!(!first.absorb(&other_link));
}
