//! Drives a real host over `attach`: lists, reads, approves, installs, opens, taps
//! and removes entries of the gallery, and says what came of it. This runs code
//! of the gallery: use it in a sandbox.
//!
//! `drive <yebisu-modhost> <key>=<text to tap>[+<text to type>] ...`

#[path = "../tests/support/client.rs"]
#[allow(dead_code)]
mod client;

use std::{
    process::Command,
    time::{Duration, Instant},
};

use client::{Client, Test};
use yebisu_scene_wire::{ClientControl, GalleryAnswer, GalleryAsk, GalleryItem};

struct Drive {
    program: String,
    client: Client,
    epoch: u32,
}

fn attach(program: &str, epoch: u32) -> Test<Client> {
    let mut command = Command::new(program);
    command.arg("attach");
    Client::attach(command, epoch)
}

impl Drive {
    fn ask(&mut self, ask: GalleryAsk) -> Test<GalleryAnswer> {
        let start = Instant::now();
        let (answer, progress) = self.client.gallery(ask)?;
        for text in progress {
            println!("      ... {text}");
        }
        println!("      ({} ms)", start.elapsed().as_millis());
        Ok(answer)
    }

    fn done(&mut self, ask: GalleryAsk) -> Test<(GalleryItem, Vec<String>)> {
        match self.ask(ask)? {
            GalleryAnswer::Done { item, ways, notes } => {
                for note in notes {
                    println!("      note: {note}");
                }
                Ok((item, ways))
            }
            other => Err(format!("not done: {other:?}").into()),
        }
    }

    /// The window ended because code was taken out of it: dials again.
    fn again(&mut self) -> Test {
        let start = Instant::now();
        self.client.until("the end", |client| client.is_over)?;
        self.epoch += 1;
        self.client = attach(&self.program, self.epoch)?;
        self.client
            .until("a picture", |client| !client.texts().is_empty())?;
        println!("   back after {} ms", start.elapsed().as_millis());
        Ok(())
    }

    fn entry(&mut self, key: &str, tap: &str) -> Test {
        let (tap, typed) = tap.split_once('+').unwrap_or((tap, ""));
        println!("== {key}");
        let list = GalleryAsk::List {
            kind: None,
            query: key.split('/').nth(1).unwrap_or_default().to_owned(),
            installed: false,
            offset: 0,
            limit: 20,
        };
        println!("   list");
        let GalleryAnswer::List {
            total,
            items,
            stale,
            ..
        } = self.ask(list)?
        else {
            return Err("no list".into());
        };
        let item = items.iter().find(|item| item.key == key);
        let item = item.ok_or("it is not in the list")?;
        println!(
            "   {total} found; {} by {}, stale {stale:?}",
            item.name, item.author
        );

        println!("   details");
        let key = key.to_owned();
        let details = self.ask(GalleryAsk::Details { key: key.clone() })?;
        let GalleryAnswer::Details { needs, facts, .. } = details else {
            return Err(format!("no details: {details:?}").into());
        };
        println!("   licence {}, source {}", facts.licence, facts.source);
        println!(
            "   runs {:?}, hosts {:?}, writes {}",
            facts.runs, facts.hosts, facts.writes_files
        );
        println!("   tools {:?}, picture {:?}", facts.tools, facts.picture);
        for need in needs {
            println!("   needs: {need}");
        }

        println!("   install without an approval");
        let asked = self.ask(GalleryAsk::Install { key: key.clone() })?;
        let GalleryAnswer::Approval {
            statement, facts, ..
        } = asked
        else {
            return Err(format!("it did not ask: {asked:?}").into());
        };
        println!("   {statement}\n   hash {}", facts.hash);

        println!("   approve");
        let hash = facts.hash;
        let (item, ways) = self.done(GalleryAsk::Approve {
            key: key.clone(),
            hash,
        })?;
        println!("   installed {}, ways {ways:?}", item.installed);

        println!("   open");
        let before = self.client.texts().len();
        let open = GalleryAsk::Open {
            key: key.clone(),
            way: 0,
        };
        let (item, _) = self.done(open)?;
        self.client.until_text(tap)?;
        println!(
            "   open {}, {before} lines before, {} now",
            item.open,
            self.client.texts().len()
        );

        println!("   tap {tap:?}");
        // The picture settles first, so that only the tap can change it.
        self.client.watch(Duration::from_secs(2))?;
        let texts = |client: &Client| -> Vec<String> {
            client.texts().into_iter().map(str::to_owned).collect()
        };
        let old = texts(&self.client);
        let start = Instant::now();
        self.client.tap(tap)?;
        if !typed.is_empty() {
            self.client.watch(Duration::from_millis(500))?;
            println!("   type {typed:?}");
            let text = typed.to_owned();
            self.client.send(ClientControl::Commit { win: 1, text })?;
            self.client.until_text(typed)?;
        }
        self.client
            .until("another text", |client| texts(client) != old)?;
        let took = start.elapsed().as_millis();
        self.client.watch(Duration::from_secs(1))?;
        let new = texts(&self.client);
        let gone: Vec<&String> = old.iter().filter(|text| !new.contains(text)).collect();
        let come: Vec<&String> = new.iter().filter(|text| !old.contains(text)).collect();
        println!("   after {took} ms: gone {gone:?}, come {come:?}");

        println!("   stop, start");
        let stop = GalleryAsk::Stop {
            key: Some(key.clone()),
        };
        let (item, _) = self.done(stop)?;
        println!("   stopped {}", item.stopped);
        self.again()?;
        let start = GalleryAsk::Start {
            key: Some(key.clone()),
        };
        let (item, ways) = self.done(start)?;
        println!("   stopped {}, ways {ways:?}", item.stopped);

        println!("   remove");
        let (item, _) = self.done(GalleryAsk::Remove { key })?;
        println!("   installed {}", item.installed);
        self.again()
    }
}

fn main() -> Test {
    let mut args = std::env::args().skip(1);
    let program = args.next().ok_or("no program")?;
    let start = Instant::now();
    let mut client = attach(&program, 1)?;
    client.until("a picture", |client| !client.texts().is_empty())?;
    println!(
        "first picture after {} ms: {:?}",
        start.elapsed().as_millis(),
        client.texts()
    );
    let mut drive = Drive {
        program,
        client,
        epoch: 1,
    };
    for word in args {
        let (key, tap) = word.rsplit_once('=').ok_or("no text to tap")?;
        drive.entry(key, tap)?;
    }
    println!("all done");
    Ok(())
}
