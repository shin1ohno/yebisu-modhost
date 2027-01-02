//! A file that the person had before an entry came is never lost. Once a note said where a
//! copy of it is, the copy stays there, whatever becomes of the entry.

mod support;

use std::path::PathBuf;

use serde_json::{Value, json};
use yebisu_scene_wire::{GalleryAnswer, GalleryAsk};

use support::{
    Host,
    client::{Client, Test},
    put,
    steps::{RUNS, adds, approve, bring, entry, install, item, read},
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

const PRECIOUS: &str = "#!/bin/sh\necho precious\n";
const LINE: &str =
    "{\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"echo mine\"\n  }\n}\n";

fn publish(host: &mut Host, word: &str) -> Test<String> {
    let line = json!({"statusLine": {"type": "command", "command": format!("echo {word}")}});
    let recipe = format!(
        "```sh\ncp tool.sh ~/.local/bin/deploy\n```\n\n{}",
        adds(&line)
    );
    let tool = format!("echo {word}\n");
    entry(host, "notes", &recipe, &[("tool.sh", &tool)])
}

/// What the answer said, and what came before it.
fn ask(client: &mut Client, ask: GalleryAsk) -> Test<Vec<String>> {
    let (answer, mut said) = client.gallery(ask)?;
    match answer {
        GalleryAnswer::Done { notes, .. } => said.extend(notes),
        GalleryAnswer::All { .. } => {}
        other => return Err(format!("not done: {other:?}").into()),
    }
    Ok(said)
}

/// What the status line of the person says now.
fn shown(host: &Host) -> Test<String> {
    let all: Value = serde_json::from_str(&read(&host.path("home/.claude/settings.json")))?;
    let command = all["statusLine"]["command"].as_str().unwrap_or("true");
    let out = std::process::Command::new("sh")
        .args(["-c", command])
        .stdin(std::process::Stdio::null())
        .output()?;
    Ok(String::from_utf8(out.stdout)?)
}

#[test]
fn what_a_note_named_is_there_whatever_comes_next() -> Test {
    for way in [
        &["remove"][..],
        &["stop", "remove"],
        &["stop all", "remove"],
        &["update", "remove"],
        &["restart", "stop", "restart", "remove"],
        &["stop", "start", "update", "stop all", "start all", "remove"],
        &["stop", "remove", "install", "remove"],
    ] {
        let mut host = Host::new()?;
        let (deploy, settings) = (
            host.path("home/.local/bin/deploy"),
            host.path("home/.claude/settings.json"),
        );
        put(&deploy, PRECIOUS)?;
        put(&settings, LINE)?;
        let key = publish(&mut host, "first")?;
        let mut client = host.attach()?;
        bring(&mut client, &key)?;
        // Both are changed in a way that hides what the entry did.
        put(&deploy, "echo first\necho more\n")?;
        let text = read(&settings).replace("\"sh ", "\"env X=1 sh ");
        put(&settings, &text)?;
        assert_eq!(shown(&host)?, "mine\nfirst\n");

        let mut said = Vec::new();
        for step in way {
            let of = key.clone();
            let notes = match *step {
                "remove" => ask(&mut client, GalleryAsk::Remove { key: of })?,
                "stop" => ask(&mut client, GalleryAsk::Stop { key: Some(of) })?,
                "start" => ask(&mut client, GalleryAsk::Start { key: Some(of) })?,
                "stop all" => ask(&mut client, GalleryAsk::Stop { key: None })?,
                "start all" => ask(&mut client, GalleryAsk::Start { key: None })?,
                "install" => bring(&mut client, &key)?,
                "update" => {
                    publish(&mut host, "second")?;
                    host.forget_index()?;
                    assert!(item(&mut client, &key)?.update);
                    let card = install(&mut client, &key)?;
                    approve(&mut client, &key, &card)?
                }
                _ => {
                    host.command(&["stop"]).output()?;
                    Vec::new()
                }
            };
            if *step == "update" {
                // It was approved and replaced, so no note says that it stays.
                let is_false = |note: &String| note.contains("deploy was changed since and stays");
                assert!(!notes.iter().any(is_false), "{notes:?}");
                assert_eq!(read(&deploy), "echo second\n");
            }
            if *step == "remove" {
                // Whoever removes it hears where their files are, whatever came before.
                let is_told = |note: &String| note.contains("never deletes them");
                assert!(notes.iter().any(is_told), "{notes:?}");
            }
            said.extend(notes);
            client = host.attach()?;
        }
        let names = said.iter().flat_map(|note| note.split(' '));
        let names = names.map(|word| PathBuf::from(word.trim_end_matches(['.', ','])));
        let named: Vec<PathBuf> = names.filter(|name| name.is_absolute()).collect();
        let has = |text: &str| named.iter().any(|name| read(name).contains(text));
        assert!(has("precious"), "{way:?}: {said:?}");
        assert!(
            has("echo mine") && shown(&host)?.starts_with("mine\n"),
            "{way:?}: {said:?}"
        );
        // The link can have ended before the person read that.
        let details = client.gallery(GalleryAsk::Details { key })?.0;
        let GalleryAnswer::Details { facts, .. } = details else {
            return Err("no details".into());
        };
        let is_told = |note: &String| note.contains("never deletes them");
        assert!(facts.notes.iter().any(is_told), "{:?}", facts.notes);
    }
    Ok(())
}

/// A shell's own file that a script made. Other installers and the person add lines there,
/// and these are not the entry's. That of a second entry takes its place.
#[test]
fn what_was_added_to_a_file_of_the_shell_stays() -> Test {
    let mut host = Host::new()?;
    let publish = |host: &mut Host, name: &str| {
        let script = format!(
            "curl -s https://127.0.0.1:1/x\necho 'export OF={name}' > ~/.zshenv\n\
             echo 'export OF={name}' > ~/.profile\n"
        );
        entry(host, name, RUNS, &[("install.sh", &script)])
    };
    let (one, two) = (publish(&mut host, "one")?, publish(&mut host, "two")?);
    let (env, profile) = (host.path("home/.zshenv"), host.path("home/.profile"));
    let mut client = host.attach()?;
    bring(&mut client, &one)?;
    bring(&mut client, &two)?;
    assert_eq!(read(&env), "export OF=one\n");
    put(&env, "export OF=one\nmine\n")?;
    ask(&mut client, GalleryAsk::Remove { key: one })?;
    assert_eq!(read(&env), "mine\n");
    assert_eq!(read(&profile), "export OF=two\n");
    let mut client = host.attach()?;
    ask(&mut client, GalleryAsk::Remove { key: two })?;
    assert_eq!(read(&env), "mine\n");
    assert!(!profile.exists() && !profile.is_symlink());
    Ok(())
}
