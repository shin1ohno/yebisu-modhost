//! Entries with steps, and what a client says and hears about them.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use yebisu_scene_wire::{ClientControl, GalleryAnswer, GalleryAsk, GalleryFacts, GalleryItem};

use super::{
    Host,
    client::{Client, Test},
};

const ABOUT: &str = "{\"title\": \"Notes\", \"place\": \"none\", \"overlay\": {\"width\": 400}}";

/// An entry with one mod, its recipe and more files. Returns its key.
pub fn entry(host: &mut Host, name: &str, recipe: &str, more: &[(&str, &str)]) -> Test<String> {
    let (main, about) = (
        format!("mods/{name}/main.js"),
        format!("mods/{name}/mod.json"),
    );
    let mut files = vec![(main.as_str(), "export default 1"), (about.as_str(), ABOUT)];
    files.push(("RECIPE.md", recipe));
    files.extend_from_slice(more);
    host.publish("mods", &format!("me/{name}"), &files)
}

/// A recipe that runs `install.sh`.
pub const RUNS: &str = "```sh\nbash install.sh\n```\n";

/// A recipe that adds JSON to the settings of Claude Code.
pub fn adds(json: &serde_json::Value) -> String {
    format!("Add to `~/.claude/settings.json` of Claude Code:\n\n```json\n{json:#}\n```\n")
}

pub struct Card {
    pub facts: Box<GalleryFacts>,
    pub needs: Vec<String>,
}

pub fn install(client: &mut Client, key: &str) -> Test<Card> {
    let key = key.to_owned();
    match client.gallery(GalleryAsk::Install { key })?.0 {
        GalleryAnswer::Approval { facts, needs, .. } => Ok(Card { facts, needs }),
        other => Err(format!("it did not ask: {other:?}").into()),
    }
}

pub fn approve(client: &mut Client, key: &str, card: &Card) -> Test<Vec<String>> {
    let (key, hash) = (key.to_owned(), card.facts.hash.clone());
    notes(client.gallery(GalleryAsk::Approve { key, hash })?.0)
}

/// Sends the approval and does not wait for its answer.
pub fn begin(client: &mut Client, id: u32, key: &str, card: &Card) -> Test {
    let (key, hash) = (key.to_owned(), card.facts.hash.clone());
    let ask = GalleryAsk::Approve { key, hash };
    client.send(ClientControl::Gallery { id, ask })
}

pub fn bring(client: &mut Client, key: &str) -> Test<Vec<String>> {
    let card = install(client, key)?;
    approve(client, key, &card)
}

pub fn remove(client: &mut Client, key: &str) -> Test<Vec<String>> {
    let key = key.to_owned();
    notes(client.gallery(GalleryAsk::Remove { key })?.0)
}

pub fn stop_all(client: &mut Client) -> Test {
    match client.gallery(GalleryAsk::Stop { key: None })?.0 {
        GalleryAnswer::All { stopped: true } => Ok(()),
        other => Err(format!("not stopped: {other:?}").into()),
    }
}

pub fn notes(answer: GalleryAnswer) -> Test<Vec<String>> {
    match answer {
        GalleryAnswer::Done { notes, .. } => Ok(notes),
        other => Err(format!("not done: {other:?}").into()),
    }
}

pub fn item(client: &mut Client, key: &str) -> Test<GalleryItem> {
    let ask = GalleryAsk::List {
        kind: None,
        query: String::new(),
        installed: false,
        offset: 0,
        limit: 50,
    };
    let GalleryAnswer::List { items, .. } = client.gallery(ask)?.0 else {
        return Err("no list".into());
    };
    let item = items.into_iter().find(|item| item.key == key);
    Ok(item.ok_or("not in the list")?)
}

/// Waits for a file that a step makes, by its path below its home folder.
pub fn until_made(host: &Host, client: &mut Client, name: &str) -> Test<PathBuf> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        for entry in fs::read_dir(host.state("setups"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path().join("home").join(name);
            if path.exists() {
                return Ok(path);
            }
        }
        client.watch(Duration::from_millis(50))?;
    }
    Err(format!("no step made {name}").into())
}

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| format!("<{error}>"))
}
