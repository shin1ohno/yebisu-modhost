use std::{cell::RefCell, fs};

use serde_json::json;

use super::*;
use crate::world::Test;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn row(place: (&str, &str), name: &str, blurb: &str, stars: u32) -> Value {
    json!({"fullName": place.0, "path": place.1, "headCommit": COMMIT, "name": name,
        "blurb": blurb, "stars": stars, "modNames": ["m"], "layoutFiles": ["layouts/a.json"]})
}

fn list(name: &str, rows: &[Value]) -> Value {
    json!({"schemaVersion": 1, "generatedAt": "2026-12-24T09:00:15.591Z", name: rows})
}

/// Answers from memory and counts how often it was asked.
struct Memory {
    answers: RefCell<Vec<Result<Option<Value>>>>,
    asked: RefCell<Vec<(String, Option<String>)>>,
}

impl Memory {
    fn new(answers: Vec<Result<Option<Value>>>) -> Self {
        Self {
            answers: RefCell::new(answers),
            asked: RefCell::default(),
        }
    }
}

impl Fetch for Memory {
    fn get(&self, url: &str, tag: Option<&str>, to: &Path) -> Result<Option<String>> {
        let asked = (url.to_owned(), tag.map(str::to_owned));
        self.asked.borrow_mut().push(asked);
        let answer = self.answers.borrow_mut().remove(0)?;
        let Some(value) = answer else {
            return Ok(None);
        };
        fs::write(to, serde_json::to_vec(&value)?)?;
        Ok(Some("\"tag\"".to_owned()))
    }
}

fn gallery() -> Vec<Result<Option<Value>>> {
    let layouts = [row(("Me/Cozy", ""), "Cozy", "A calm window", 9)];
    let mods = [
        row(("me/tools", "clock"), "Clock", "Shows the time", 1),
        row(("you/clock", ""), "Alarm", "Not only a clock", 50),
    ];
    vec![
        Ok(Some(list("layouts", &layouts))),
        Ok(Some(list("mods", &mods))),
    ]
}

fn failure() -> Result<Option<Value>> {
    Err(Error::Program {
        name: "curl",
        why: "no network".to_owned(),
    })
}

fn later(cache: &Cache, change: impl FnOnce(&mut State)) -> Result<()> {
    let mut state: State = disk::read_json(&cache.state_file())?;
    change(&mut state);
    disk::write_json(&cache.state_file(), &state)
}

#[test]
fn the_index_is_kept_and_asked_for_once_an_hour() -> Test {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().join("index"), "https://gallery.invalid/");
    assert!(matches!(cache.read(), Err(Error::NoIndex(_))));
    let memory = Memory::new(gallery());
    assert!(cache.renew(&memory, false)?);
    assert!(!cache.renew(&memory, false)?);
    let asked = memory.asked.borrow().clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].0, "https://gallery.invalid/layouts/index.json");

    // After an hour it asks with the tags it got, and nothing is new.
    later(&cache, |state| (state.checked, state.tried) = (1, 1))?;
    let memory = Memory::new(vec![Ok(None), Ok(None)]);
    assert!(!cache.renew(&memory, false)?);
    assert_eq!(memory.asked.borrow()[1].1.as_deref(), Some("\"tag\""));
    let listing = cache.read()?;
    assert_eq!(listing.entries.len(), 3);
    assert_eq!(listing.made, "2026-12-24T09:00:15.591Z");
    assert_eq!(listing.entries[0].key, "layouts:me/cozy/");
    Ok(())
}

#[test]
fn without_a_network_the_old_files_stay() -> Test {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().to_owned(), "https://gallery.invalid");
    cache.renew(&Memory::new(gallery()), false)?;
    later(&cache, |state| (state.checked, state.tried) = (1, 1))?;
    let memory = Memory::new(vec![failure()]);
    assert!(!cache.renew(&memory, false)?);
    let listing = cache.read()?;
    assert_eq!(listing.entries.len(), 3);
    assert_eq!(listing.problem.as_deref(), Some("curl: no network"));
    // It waits before it tries again.
    assert!(!cache.renew(&memory, false)?);
    assert_eq!(memory.asked.borrow().len(), 1);

    // A file that cannot be read does not take the place of the old one.
    let broken = json!({"schemaVersion": 2, "layouts": []});
    cache.renew(&Memory::new(vec![Ok(Some(broken))]), true)?;
    let listing = cache.read()?;
    assert_eq!(listing.entries.len(), 3);
    assert!(listing.problem.is_some());
    assert_eq!(place::files::names(folder.path()).len(), 3);
    Ok(())
}

#[test]
fn entries_with_dangerous_names_are_left_out() {
    let good = row(("a/b", "x/y"), "n", "b", 0);
    assert!(entry(&good, "mods", Kind::Mod).is_some());
    for (key, value) in [
        ("fullName", "a"),
        ("fullName", "a/b/c"),
        ("fullName", "-a/b"),
        ("fullName", "a/.."),
        ("fullName", "a/b c"),
        ("path", "../x"),
        ("path", "/etc"),
        ("path", "x/.git"),
        ("path", "x\ny"),
        ("headCommit", "HEAD"),
        ("headCommit", ""),
    ] {
        let mut bad = good.clone();
        bad[key] = value.into();
        assert!(entry(&bad, "mods", Kind::Mod).is_none(), "{key} {value:?}");
    }
    assert!(is_repository("me/.github"));
}

#[test]
fn searching_finds_names_first_and_then_stars() -> Test {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().to_owned(), "https://gallery.invalid");
    cache.renew(&Memory::new(gallery()), false)?;
    let listing = cache.read()?;
    let names = |kind, words: &str| -> Vec<String> {
        let words = words.to_owned();
        let found = listing.search(&Query { kind, words });
        found.iter().map(|entry| entry.name.clone()).collect()
    };
    assert_eq!(names(None, ""), ["Alarm", "Cozy", "Clock"]);
    assert_eq!(names(None, " CLOCK "), ["Clock", "Alarm"]);
    assert_eq!(names(None, "only clock"), ["Alarm"]);
    assert_eq!(names(Some(Kind::Layout), ""), ["Cozy"]);
    assert_eq!(names(Some(Kind::Layout), "clock"), Vec::<String>::new());
    Ok(())
}

#[test]
fn new_repositories_add_their_mods() -> Test {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().to_owned(), "https://gallery.invalid");
    cache.renew(&Memory::new(gallery()), false)?;
    let mut index = place::Index::from_text("me/tools 3\n\tclock/mods/other\n");
    cache.read()?.complete(&mut index);
    let known = index.0.get("m").ok_or("no mod")?;
    let places: Vec<_> = known
        .iter()
        .map(|known| (known.repository.as_str(), known.path.as_str()))
        .collect();
    assert_eq!(places, [("me/cozy", "mods/m"), ("you/clock", "mods/m")]);
    assert!(place::Index::known().0.len() > 6000);
    Ok(())
}

/// Asks the real server; for `cargo test -- --ignored`.
#[test]
#[ignore = "needs the network"]
fn the_official_index_can_be_read() -> Test {
    let folder = tempfile::tempdir()?;
    let cache = Cache::new(folder.path().to_owned(), OFFICIAL);
    assert!(cache.renew(&Curl, false)?);
    let listing = cache.read()?;
    assert!(listing.entries.len() > 2000 && listing.problem.is_none());
    assert!(!cache.renew(&Curl, true)?, "the tags are not used");
    Ok(())
}
