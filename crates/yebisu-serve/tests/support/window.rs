//! A stand-in for `yebisu-window`, which CI cannot build: it speaks the wire on
//! `$YEBISU_REMOTE` and Herdr's commands on its control socket, and draws its
//! state as lines of text. A tap on a line changes it.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use yebisu_scene_wire::{
    Area, ClientControl, ClientMessage, FrameEncoder, HostControl, Notes, Scene, TextLine,
    Viewport, limits::VERSION, read_message,
};

use super::client::Test;

const LINE: u16 = 40;

#[derive(Default)]
struct Screen {
    layout: String,
    dialogs: Vec<String>,
    taps: BTreeMap<String, u32>,
    link: Option<Link>,
}

struct Link {
    encoder: FrameEncoder,
    stream: UnixStream,
}

#[derive(Clone)]
struct Fake {
    app: PathBuf,
    screen: Arc<Mutex<Screen>>,
}

fn env(name: &str) -> Test<PathBuf> {
    Ok(std::env::var_os(name)
        .ok_or("a variable is missing")?
        .into())
}

/// Runs until it is told to quit.
pub fn run() -> Test {
    let app = env("HERDR_APP_HOME")?;
    let fake = Fake {
        app: app.clone(),
        screen: Arc::default(),
    };
    fake.screen().layout = "main".to_owned();
    let control = app.join("herdr-app.sock");
    let _ = fs::remove_file(&control);
    let commands = UnixListener::bind(&control)?;
    let other = fake.clone();
    thread::spawn(move || {
        for stream in commands.incoming().flatten() {
            let _ = other.command(stream);
        }
    });
    for stream in UnixListener::bind(env("YEBISU_REMOTE")?)?.incoming() {
        let (fake, stream) = (fake.clone(), stream?);
        thread::spawn(move || {
            let _ = fake.client(stream);
        });
    }
    Ok(())
}

impl Fake {
    fn screen(&self) -> MutexGuard<'_, Screen> {
        self.screen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn command(&self, mut stream: UnixStream) -> Test {
        let mut line = String::new();
        BufReader::new(&stream).read_line(&mut line)?;
        let asked: Value = serde_json::from_str(&line)?;
        let answer = match asked["do"].as_str() {
            None => {
                let screen = self.screen();
                json!({"layout": screen.layout, "overlays": screen.dialogs, "errors": []})
            }
            Some(command) => self.act(command, asked["args"]["name"].as_str()),
        };
        stream.write_all(format!("{answer}\n").as_bytes())?;
        if asked["do"] == "app.quit" {
            std::process::exit(0);
        }
        self.draw();
        Ok(())
    }

    fn act(&self, command: &str, name: Option<&str>) -> Value {
        let name = name.unwrap_or_default().to_owned();
        let has = |path: String| self.app.join(path).is_file();
        let mut screen = self.screen();
        match command {
            "layout.switch" if name == "main" || has(format!("layouts/{name}.json")) => {
                screen.layout = name;
            }
            "mod.open" if has(format!("mods/{name}/main.js")) => {
                // What a mod can do with Herdr's `exec`.
                let script = self.app.join(format!("mods/{name}/start.sh"));
                let _ = script
                    .is_file()
                    .then(|| Command::new("sh").arg(script).status());
                screen.dialogs.push(name);
            }
            "overlay.close" => drop(screen.dialogs.pop()),
            "app.quit" => {}
            _ => return json!({"error": format!("cannot do {command} {name}")}),
        }
        json!({"ok": true})
    }

    fn client(&self, stream: UnixStream) -> Test {
        let mut input = BufReader::new(stream.try_clone()?);
        while let Some(message) = read_message(&mut input)? {
            let heard = ClientMessage::read(&message)?;
            if let ClientMessage::Control(ClientControl::Hello { .. }) = &heard {
                self.screen().link = None;
            }
            match heard {
                ClientMessage::Ack(frame) => {
                    if let Some(link) = &mut self.screen().link {
                        link.encoder.acknowledge(message.epoch, frame)?;
                    }
                }
                ClientMessage::Resync(_) => {}
                ClientMessage::Control(control) => {
                    if let Some(viewport) = control.viewport() {
                        self.start(message.epoch, viewport, stream.try_clone()?)?;
                    }
                    self.hear(control, &stream)?;
                }
            }
            self.draw();
        }
        Ok(())
    }

    fn start(&self, epoch: u32, viewport: Viewport, mut stream: UnixStream) -> Test {
        let mut encoder = FrameEncoder::new(epoch, viewport)?;
        encoder.set_main(1);
        let hello = HostControl::Hello {
            version: "stand-in".to_owned(),
            herdr: "0.1.21".to_owned(),
            wire: VERSION,
        };
        let window = HostControl::Window {
            win: 1,
            title: "Herdr".to_owned(),
            main: true,
        };
        for control in [hello, window] {
            stream.write_all(&control.to_bytes(epoch)?)?;
        }
        self.screen().link = Some(Link { encoder, stream });
        Ok(())
    }

    fn hear(&self, control: ClientControl, mut stream: &UnixStream) -> Test {
        match control {
            ClientControl::Ping { n } => stream.write_all(&HostControl::Pong { n }.to_bytes(1)?)?,
            ClientControl::Release { y, .. } => {
                let lines = self.lines();
                let line = lines.get((y / f32::from(LINE)) as usize);
                if line.is_some_and(|line| line == "crash") {
                    std::process::exit(3);
                }
                if line.is_some_and(|line| line == "hang up") {
                    // As one that takes its time to end: nobody reaches it.
                    fs::remove_file(env("YEBISU_REMOTE")?)?;
                    stream.shutdown(Shutdown::Both)?;
                    thread::sleep(Duration::from_secs(1));
                    std::process::exit(3);
                }
                if let Some(line) = line {
                    let name = line.split(':').next().unwrap_or_default();
                    *self.screen().taps.entry(name.to_owned()).or_default() += 1;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn lines(&self) -> Vec<String> {
        let screen = self.screen();
        let mut names = vec![format!("layout {}", screen.layout)];
        names.extend(screen.dialogs.iter().map(|name| format!("dialog {name}")));
        let taps = |name: &String| screen.taps.get(name).copied().unwrap_or_default();
        let mut lines: Vec<String> = names
            .iter()
            .map(|name| format!("{name}: {} taps", taps(name)))
            .collect();
        lines.extend(["crash", "hang up"].map(str::to_owned));
        lines
    }

    fn draw(&self) {
        let mut notes = Notes::default();
        for (at, text) in (0_u16..).zip(self.lines()) {
            let area = Area {
                x: 0,
                y: at * LINE,
                w: 400,
                h: LINE,
            };
            notes.lines.push(TextLine { area, text });
        }
        if let Some(Link { encoder, stream }) = &mut self.screen().link {
            let viewport = encoder.viewport();
            let scene = Scene {
                window: 1,
                width: viewport.width,
                height: viewport.height,
                scale: viewport.scale,
                ..Scene::default()
            };
            if let Ok(Some(encoded)) = encoder.encode(&scene, &notes) {
                let _ = stream.write_all(&encoded.bytes);
            }
        }
    }
}
