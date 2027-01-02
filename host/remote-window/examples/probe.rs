//! Attaches to a running window in the place of the iPad and speaks the wire.
//! For looking at a window by hand and for checks against a real Herdr.
//!
//! `probe <socket> [width height scale]` with logical points. Commands, one per
//! line: `tap <text>`, `long <text>`, `type <text>`, `key <name>`,
//! `wait <text>`, `gone <text>`, `scroll <text> <dy>`, `sleep <ms>`, `screen`,
//! `heard`, `counts`, `latency <text> <times>` (from a tap to the next picture).
//! The first that fails ends it with status 1.

#[path = "../tests/support/client.rs"]
#[allow(dead_code)]
mod client;

use std::{
    io::BufRead,
    path::Path,
    time::{Duration, Instant},
};

use client::{Client, Outcome};
use yebisu_scene_wire::{ClientControl, Mods, Phase, Viewport};

fn main() -> Outcome {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let socket = arguments
        .first()
        .ok_or("probe <socket> [width height scale]")?;
    let number = |at: usize, or: f32| match arguments.get(at) {
        Some(text) => text.parse(),
        None => Ok(or),
    };
    let scale = number(3, 2.0)?;
    let viewport = Viewport {
        width: (number(1, 1194.0)? * scale).round() as u16,
        height: (number(2, 834.0)? * scale).round() as u16,
        scale,
    };
    let mut client = Client::attach(Path::new(socket), viewport)?;
    client.until("a picture", |client| !client.frames.is_empty())?;
    let mut pings = 0;
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        run(&mut client, command, rest).map_err(|error| format!("{line}: {error}"))?;
        // Everything the host did about it is here before the next command.
        pings += 1;
        client.quiet(pings)?;
    }
    Ok(())
}

/// A line that contains the text, if none is exactly this.
fn find(client: &Client, text: &str) -> String {
    let texts = client.texts();
    let exact = texts.iter().find(|line| *line == text);
    let found = exact.or_else(|| texts.iter().find(|line| line.contains(text)));
    found.cloned().unwrap_or_else(|| text.to_owned())
}

fn run(client: &mut Client, command: &str, rest: &str) -> Outcome {
    let contains = |client: &Client| client.texts().iter().any(|line| line.contains(rest));
    match command {
        "" | "#" => Ok(()),
        "tap" => client.tap(&find(client, rest)),
        "long" => client.long_press(&find(client, rest)),
        "type" => {
            let win = client.front();
            let text = rest.to_owned();
            client.send(ClientControl::Commit { win, text })
        }
        "key" => client.key(rest, None, Mods::default()),
        "wait" => client.until(rest, contains),
        "gone" => client.until(rest, |client| !contains(client)),
        "scroll" => {
            let (text, dy) = rest.rsplit_once(' ').ok_or("scroll <text> <dy>")?;
            let (win, x, y) = client.place(&find(client, text))?;
            client.send(ClientControl::Scroll {
                win,
                x,
                y,
                dx: 0.0,
                dy: dy.parse()?,
                phase: Phase::Moved,
                mods: Mods::default(),
            })
        }
        "sleep" => {
            std::thread::sleep(Duration::from_millis(rest.parse()?));
            Ok(())
        }
        "screen" => {
            println!("{}", client.texts().join("\n"));
            Ok(())
        }
        "heard" => {
            for control in &client.heard {
                println!("{control:?}");
            }
            Ok(())
        }
        "counts" => {
            println!("{:?}", client.counts);
            Ok(())
        }
        "latency" => {
            let (text, times) = rest.rsplit_once(' ').ok_or("latency <text> <times>")?;
            latency(client, text, times.parse()?)
        }
        other => Err(format!("unknown command {other:?}").into()),
    }
}

/// Taps when nothing has moved for a while, so the picture is the tap's.
fn latency(client: &mut Client, text: &str, times: u32) -> Outcome {
    let mut waits = Vec::new();
    for n in 0..times {
        std::thread::sleep(Duration::from_millis(300));
        client.quiet(1_000_000 + n)?;
        let text = find(client, text);
        let before = client.counts.frames;
        let start = Instant::now();
        client.tap(&text)?;
        client.until("a picture", |client| client.counts.frames > before)?;
        waits.push(start.elapsed());
    }
    waits.sort();
    let at = |part: usize| waits.get(waits.len() * part / 100);
    println!("half within {:?}, 9 of 10 within {:?}", at(50), at(90));
    Ok(())
}
