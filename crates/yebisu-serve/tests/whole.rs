//! An update is all or nothing. If it is refused, fails or is cut short, the home folder,
//! the approval and the mod are those of the version that was there, or the person is told.

mod support;

use std::{fs, time::Duration};

use serde_json::{Value, json};
use yebisu_scene_wire::{GalleryAnswer, GalleryAsk, GalleryFacts, GalleryItem};

use support::{
    Host,
    client::{Client, Test},
    steps::{RUNS, adds, begin, bring, entry, install, item, read, remove, until_made},
};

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

const LOADS: &str = "curl -s https://127.0.0.1:1/x\n";

/// A version with a file of each kind in the home folder. `more` runs in its script.
fn publish(host: &mut Host, word: &str, more: &str, files: &[(&str, &str)]) -> Test<String> {
    let hook = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": format!("echo {word}-hook")}
    ]}]}});
    let recipe = format!(
        "{RUNS}\n```sh\ncp tool.sh ~/.local/bin/deploy\ncp -r skill ~/.claude/skills/notes\n```\n\n{}",
        adds(&hook)
    );
    let script = format!(
        "{LOADS}echo {word} >> {}\necho 'echo {word}' > ~/.zshenv\n{more}",
        host.path("ran").display()
    );
    let (main, tool, skill) = (
        format!("export default '{word}'"),
        format!("echo {word}\n"),
        format!("{word}\n"),
    );
    let mut all = vec![
        ("mods/notes/main.js", main.as_str()),
        ("install.sh", &script),
        ("tool.sh", &tool),
        ("skill/SKILL.md", &skill),
    ];
    all.extend_from_slice(files);
    entry(host, "notes", &recipe, &all)
}

/// Every file of the person that an entry could have changed, and the mod.
fn now(host: &Host) -> Vec<String> {
    let home = host.path("home");
    [
        home.join(".zshenv"),
        home.join(".local/bin/deploy"),
        home.join(".claude/skills/notes/SKILL.md"),
        home.join(".claude/settings.json"),
        host.app("mods/notes/main.js"),
    ]
    .map(|path| read(&path))
    .into()
}

fn failed(client: &mut Client, ask: GalleryAsk) -> Test<String> {
    match client.gallery(ask)?.0 {
        GalleryAnswer::Failed { text } => Ok(text),
        other => Err(format!("it did not fail: {other:?}").into()),
    }
}

fn approval_of(key: &str, hash: &str) -> GalleryAsk {
    GalleryAsk::Approve {
        key: key.to_owned(),
        hash: hash.to_owned(),
    }
}

fn details(client: &mut Client, key: &str) -> Test<(GalleryItem, Box<GalleryFacts>)> {
    let key = key.to_owned();
    match client.gallery(GalleryAsk::Details { key })?.0 {
        GalleryAnswer::Details { item, facts, .. } => Ok((item, facts)),
        other => Err(format!("no details: {other:?}").into()),
    }
}

/// The first version is there and runs, nothing else of the entry is, and it can go
/// without a trace.
fn is_as_before(host: &mut Host, key: &str, before: &[String]) -> Test {
    let mut client = host.attach()?;
    let item = item(&mut client, key)?;
    assert_eq!(now(host), before);
    assert!(
        item.installed && !item.stopped && item.update,
        "it is another one: {item:?}"
    );
    assert_eq!(host.versions().len(), 1, "half of another version is left");
    // It asks for the update again, and not for what runs.
    install(&mut client, key)?;
    host.command(&["stop"]).output()?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    assert_eq!(now(host), before, "another one after a new start");
    assert_eq!(remove(&mut client, key)?, Vec::<String>::new());
    assert!(!host.path("home/.zshenv").exists() && !host.path("home/.local/bin/deploy").exists());
    Ok(())
}

/// Its file has the place of another entry's. That is known before anything runs, and
/// before the person is asked for a yes.
#[test]
fn what_cannot_come_in_is_refused_before_the_first_step() -> Test {
    let mut host = Host::new()?;
    let files = |word: &'static str| {
        [
            (
                "mods/notes/more.js",
                "play('sounds/a.wav'); exec('sh', ['sounds/play.sh'])",
            ),
            ("sounds/play.sh", word),
        ]
    };
    let mut other = files("other").to_vec();
    other[0].0 = "mods/other/more.js";
    let other = entry(&mut host, "other", "Nothing.", &other)?;
    let key = publish(&mut host, "first", "", &[])?;
    let mut client = host.attach()?;
    bring(&mut client, &other)?;
    bring(&mut client, &key)?;
    assert!(host.app("sounds/play.sh").exists());
    let before = now(&host);

    publish(&mut host, "second", "", &files("second"))?;
    host.forget_index()?;
    item(&mut client, &key)?;
    let text = failed(&mut client, GalleryAsk::Install { key: key.clone() })?;
    assert!(
        text.contains("sounds/play.sh is already there") && text.contains("as it was"),
        "{text}"
    );
    // The page can be read all the same, and says why.
    let (_, facts) = details(&mut client, &key)?;
    let is_told = |note: &String| note.contains("cannot be installed as things are");
    assert!(facts.notes.iter().any(is_told), "{:?}", facts.notes);
    assert_eq!(read(&host.path("ran")), "first\n");
    drop(client);
    assert_eq!(now(&host), before);

    // Once the other one is gone, nothing is in the way.
    let mut client = host.attach()?;
    remove(&mut client, &other)?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    assert_ne!(now(&host), before);
    Ok(())
}

/// Nobody can know before that this fails: its steps run, and then a program that they
/// made finds no place.
#[test]
fn an_update_that_fails_at_its_end_changes_nothing() -> Test {
    let mut host = Host::new()?;
    let key = publish(&mut host, "first", "", &[])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let before = now(&host);
    fs::write(host.state("programs"), "no folder")?;
    let program = "mkdir -p ~/.local/bin; echo x > ~/.local/bin/a-tool\n\
                   chmod +x ~/.local/bin/a-tool\n";
    publish(&mut host, "second", program, &[])?;
    host.forget_index()?;
    item(&mut client, &key)?;
    let card = install(&mut client, &key)?;
    assert_eq!(now(&host), before);
    let text = failed(&mut client, approval_of(&key, &card.facts.hash))?;
    assert!(text.contains("as it was"), "{text}");
    assert_eq!(read(&host.path("ran")), "first\nsecond\n");
    fs::remove_file(host.state("programs"))?;
    is_as_before(&mut host, &key, &before)
}

/// The host ends while the steps of the new version run.
#[test]
fn an_update_that_is_cut_short_changes_nothing() -> Test {
    let mut host = Host::new()?;
    let key = publish(&mut host, "first", "", &[])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let before = now(&host);
    publish(&mut host, "second", "touch ~/.begun; sleep 5\n", &[])?;
    host.forget_index()?;
    item(&mut client, &key)?;
    let card = install(&mut client, &key)?;
    begin(&mut client, 900, &key, &card)?;
    until_made(&host, &mut client, ".begun")?;
    // What the version before left is not touched while the new one is made.
    assert_eq!(now(&host), before);
    let status = host.status()?.ok_or("it does not run")?;
    let process = status["process"].as_i64().ok_or("no process")?;
    let out = std::process::Command::new("kill")
        .args(["-9", &process.to_string()])
        .status()?;
    assert!(out.success());
    drop(client);
    std::thread::sleep(Duration::from_secs(1));
    is_as_before(&mut host, &key, &before)
}

/// The host ended in the middle of changing the names, so some are of neither version.
#[test]
fn what_was_half_in_is_brought_back() -> Test {
    let mut host = Host::new()?;
    let key = publish(&mut host, "first", "", &[])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let before = now(&host);
    publish(&mut host, "second", "", &[])?;
    host.forget_index()?;
    assert!(item(&mut client, &key)?.update);
    host.command(&["stop"]).output()?;

    let records = host.app(".gallery.json");
    let mut all: Value = serde_json::from_str(&read(&records))?;
    all[&key]["pending"] = true.into();
    fs::write(&records, all.to_string())?;
    fs::write(host.app("mods/notes/main.js"), "export default 'second'")?;
    fs::remove_file(host.path("home/.zshenv"))?;
    fs::remove_file(host.path("home/.claude/skills/notes"))?;
    is_as_before(&mut host, &key, &before)
}

/// Whoever stops the entry, or everything, means the update too. What is stopped is the
/// version before, and that comes back.
#[test]
fn stopping_calls_an_update_off() -> Test {
    for is_all in [false, true] {
        let mut host = Host::new()?;
        let key = publish(&mut host, "first", "", &[])?;
        let mut client = host.attach()?;
        bring(&mut client, &key)?;
        let before = now(&host);
        publish(&mut host, "second", "touch ~/.begun; sleep 30\n", &[])?;
        host.forget_index()?;
        item(&mut client, &key)?;
        let card = install(&mut client, &key)?;
        begin(&mut client, 900, &key, &card)?;
        until_made(&host, &mut client, ".begun")?;
        let of = (!is_all).then(|| key.clone());
        client.gallery(GalleryAsk::Stop { key: of.clone() })?;
        let mut client = host.attach()?;
        client.watch(Duration::from_secs(2))?;
        assert!(item(&mut client, &key)?.stopped);
        assert!(!host.path("home/.zshenv").exists());
        client.gallery(GalleryAsk::Start { key: of })?;
        is_as_before(&mut host, &key, &before)?;
    }
    Ok(())
}

/// Its files are gone from this host, and the repository too. So nobody can bring it back,
/// and that is said until it runs again.
#[test]
fn what_cannot_be_brought_back_is_told() -> Test {
    let mut host = Host::new()?;
    let key = publish(&mut host, "first", "", &[])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let before = now(&host);
    drop(client);
    host.command(&["stop"]).output()?;
    let records = host.app(".gallery.json");
    let text = read(&records).replacen("{\n", "{\n  \"pending\": true,\n", 2);
    let text = text.replacen("  \"pending\": true,\n", "", 1);
    fs::write(&records, text)?;
    let (there, away) = (host.path("repositories/me"), host.path("away"));
    fs::rename(&there, &away)?;
    fs::remove_dir_all(host.state("commits"))?;

    let mut client = host.attach()?;
    assert!(item(&mut client, &key)?.stopped);
    assert!(!host.path("home/.zshenv").exists());
    fs::rename(&away, &there)?;
    let (_, facts) = details(&mut client, &key)?;
    let is_told = |note: &String| note.contains("could not be brought back");
    assert!(facts.notes.iter().any(is_told), "{:?}", facts.notes);
    let ask = GalleryAsk::Start {
        key: Some(key.clone()),
    };
    support::steps::notes(client.gallery(ask)?.0)?;
    assert_eq!(now(&host), before);
    let (_, facts) = details(&mut client, &key)?;
    assert!(!facts.notes.iter().any(is_told), "{:?}", facts.notes);
    Ok(())
}
