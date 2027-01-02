//! The state of a step follows from what lies there now and from what is allowed now, not
//! from what happened once. And what the card says is what will be written.

mod support;

use std::fs;

use serde_json::json;
use yebisu_scene_wire::{GalleryAnswer, GalleryAsk, GalleryFacts, GalleryStep, GalleryStepState};

use support::{
    Host,
    client::{Client, Test},
    put,
    steps::{RUNS, adds, approve, bring, entry, install, item, notes, read, remove},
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
const DEPLOY: &str = "~/.local/bin/deploy";
const SETTINGS: &str = "~/.claude/settings.json";
const SKILL: &str = "~/.claude/skills/notes";

/// A script that adds to the notes of the agent, a program, a skill and a hook.
fn publish(host: &mut Host, name: &str, word: &str) -> Test<String> {
    let hook = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": format!("echo {word}-hook")}
    ]}]}});
    let recipe = format!(
        "{RUNS}\n```sh\ncp tool.sh ~/.local/bin/deploy\ncp -r skill ~/.claude/skills/notes\n```\n\n{}",
        adds(&hook)
    );
    let script = format!("{LOADS}echo {word} >> ~/.claude/CLAUDE.md\n");
    let (tool, skill) = (format!("echo {word}\n"), format!("{word}\n"));
    let files = [
        ("install.sh", script.as_str()),
        ("tool.sh", &tool),
        ("skill/SKILL.md", &skill),
    ];
    entry(host, name, &recipe, &files)
}

fn details(client: &mut Client, key: &str) -> Test<Box<GalleryFacts>> {
    let key = key.to_owned();
    match client.gallery(GalleryAsk::Details { key })?.0 {
        GalleryAnswer::Details { facts, .. } => Ok(facts),
        other => Err(format!("no details: {other:?}").into()),
    }
}

fn step<'a>(facts: &'a GalleryFacts, file: &str) -> Test<&'a GalleryStep> {
    let step = facts.steps.iter().find(|step| step.file == file);
    Ok(step.ok_or_else(|| format!("no step for {file}: {:?}", facts.steps))?)
}

/// Installs without a yes, because nothing is asked.
fn again(host: &mut Host, client: Client, key: &str) -> Test<(Client, Vec<String>)> {
    let mut client = client;
    let ask = GalleryAsk::Install {
        key: key.to_owned(),
    };
    let notes = notes(client.gallery(ask)?.0)?;
    // It came in again, so the window ended, and with it the link.
    Ok((host.attach()?, notes))
}

/// An entry with everything of it in place, that of its script too.
fn all_in(host: &mut Host) -> Test<(Client, String)> {
    put(&host.path("home/.claude/CLAUDE.md"), "mine\n")?;
    let key = publish(host, "notes", "first")?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let card = install(&mut client, &key)?;
    approve(&mut client, &key, &card)?;
    let mut client = host.attach()?;
    let facts = details(&mut client, &key)?;
    assert!(facts.approved, "{:?}", facts.steps);
    for step in &facts.steps {
        assert_eq!(step.state, GalleryStepState::Done, "{step:?}");
    }
    Ok((client, key))
}

/// The person wrote something of their own in its place, or another entry did.
#[test]
fn what_would_be_written_over_is_asked_for() -> Test {
    for by_entry in [false, true] {
        let mut host = Host::new()?;
        let deploy = host.path("home/.local/bin/deploy");
        let (mut client, key) = all_in(&mut host)?;
        let other = publish(&mut host, "other", "other")?;
        let theirs = match by_entry {
            true => {
                host.forget_index()?;
                item(&mut client, &other)?;
                bring(&mut client, &other)?;
                "echo other\n"
            }
            false => {
                put(&deploy, "echo mine, by hand\n")?;
                "echo mine, by hand\n"
            }
        };
        assert_eq!(read(&deploy), theirs);
        let facts = details(&mut client, &key)?;
        assert_eq!(step(&facts, DEPLOY)?.state, GalleryStepState::Asks);
        assert!(!facts.approved);

        let card = install(&mut client, &key)?;
        let shown = step(&card.facts, DEPLOY)?;
        assert_eq!(shown.state, GalleryStepState::Asks, "{shown:?}");
        assert!(shown.difference.contains(&format!("-{}", theirs.trim())));
        // The rest is there, so nothing of it changes and none of it is asked for.
        for file in [SKILL, SETTINGS] {
            let step = step(&card.facts, file)?;
            assert_eq!(step.state, GalleryStepState::Done, "{step:?}");
            assert_eq!(step.difference, "");
        }
        let told = approve(&mut client, &key, &card)?;
        assert_eq!(read(&deploy), "echo first\n");
        let is_false = |note: &String| note.contains("deploy was changed since and stays");
        assert!(!told.iter().any(is_false), "{told:?}");

        let mut client = host.attach()?;
        remove(&mut client, &key)?;
        assert_eq!(read(&deploy), theirs);
    }
    Ok(())
}

/// What somebody took away since is not done any more. It was allowed, so nobody is asked.
#[test]
fn what_is_gone_waits_and_comes_back_without_a_question() -> Test {
    let mut host = Host::new()?;
    let (mut client, key) = all_in(&mut host)?;
    let home = host.path("home");
    let hook = read(&home.join(".claude/settings.json"));
    fs::remove_file(home.join(".local/bin/deploy"))?;
    fs::remove_file(home.join(".claude/skills/notes"))?;
    put(&home.join(".claude/settings.json"), "{}\n")?;
    put(&home.join(".claude/CLAUDE.md"), "mine\n")?;
    let facts = details(&mut client, &key)?;
    for file in [DEPLOY, SKILL, SETTINGS, "~/.claude/CLAUDE.md"] {
        let step = step(&facts, file)?;
        assert_eq!(step.state, GalleryStepState::Waiting, "{step:?}");
    }
    let (mut client, _) = again(&mut host, client, &key)?;
    assert_eq!(read(&home.join(".local/bin/deploy")), "echo first\n");
    assert_eq!(read(&home.join(".claude/skills/notes/SKILL.md")), "first\n");
    assert_eq!(read(&home.join(".claude/CLAUDE.md")), "mine\nfirst\n");
    assert_eq!(read(&home.join(".claude/settings.json")), hook);
    let facts = details(&mut client, &key)?;
    let is_done = |step: &GalleryStep| step.state == GalleryStepState::Done;
    assert!(facts.steps.iter().all(is_done), "{:?}", facts.steps);
    Ok(())
}

/// Another entry that comes or goes changes what lies below the files of this one. What is
/// there already is not asked for again, and comes back after a stop.
#[test]
fn what_is_in_place_is_not_asked_for_again() -> Test {
    let mut host = Host::new()?;
    let home = host.path("home");
    let (deploy, settings) = (
        home.join(".local/bin/deploy"),
        home.join(".claude/settings.json"),
    );
    put(&home.join(".claude/CLAUDE.md"), "mine\n")?;
    // Started together, the first one comes last.
    let late = publish(&mut host, "z-first", "first")?;
    let early = publish(&mut host, "a-second", "second")?;
    let third = publish(&mut host, "m-third", "third")?;
    let mut client = host.attach()?;
    for key in [&late, &early, &third] {
        bring(&mut client, key)?;
    }
    let hooks = |words: &[&str]| -> bool {
        let text = read(&settings);
        let all = ["first", "second", "third"];
        all.iter()
            .all(|word| text.contains(&format!("echo {word}-hook")) == words.contains(word))
    };
    assert!(hooks(&["first", "second", "third"]));
    // What was below the program of the third one goes.
    remove(&mut client, &early)?;
    let mut client = host.attach()?;
    assert_eq!(read(&deploy), "echo third\n");
    for (key, file) in [(&third, DEPLOY), (&third, SETTINGS), (&late, SETTINGS)] {
        let facts = details(&mut client, key)?;
        let step = step(&facts, file)?;
        assert_eq!(step.state, GalleryStepState::Done, "{step:?}");
    }
    let asks = |facts: &GalleryFacts| {
        let steps = facts.steps.iter();
        let steps = steps.filter(|step| step.state == GalleryStepState::Asks);
        steps.map(|step| step.file.clone()).collect::<Vec<_>>()
    };
    let facts = details(&mut client, &third)?;
    assert_eq!(asks(&facts), ["~/.claude/CLAUDE.md"]);

    client.gallery(GalleryAsk::Stop { key: None })?;
    assert!(!settings.exists() && !deploy.exists());
    let mut client = host.attach()?;
    let (_, said) = client.gallery(GalleryAsk::Start { key: None })?;
    assert!(hooks(&["first", "third"]), "{said:?}: {}", read(&settings));
    Ok(())
}

/// Each of two entries puts its status line around the one that is there, and so does a
/// script. The one that is within another one is there all the same.
#[test]
fn a_status_line_within_another_one_is_in_place() -> Test {
    let mut host = Host::new()?;
    let settings = host.path("home/.claude/settings.json");
    let line = |command: &str| json!({"statusLine": {"type": "command", "command": command}});
    put(&settings, &format!("{:#}\n", line("echo mine")))?;
    let script = format!(
        "{LOADS}sed -i.old 's/echo mine/echo mine; echo script/' ~/.claude/settings.json\n"
    );
    let scripted = entry(&mut host, "scripted", RUNS, &[("install.sh", &script)])?;
    let one = entry(&mut host, "one", &adds(&line("echo one")), &[])?;
    let two = entry(&mut host, "two", &adds(&line("echo two")), &[])?;
    let mut client = host.attach()?;
    bring(&mut client, &scripted)?;
    let card = install(&mut client, &scripted)?;
    approve(&mut client, &scripted, &card)?;
    let mut client = host.attach()?;
    for key in [&one, &two] {
        bring(&mut client, key)?;
    }
    for key in [&scripted, &one, &two] {
        let facts = details(&mut client, key)?;
        let is_done = |step: &GalleryStep| step.state == GalleryStepState::Done;
        assert!(
            facts.approved && facts.steps.iter().all(is_done),
            "{:?}",
            facts.steps
        );
    }
    // Once the person has a line of their own again, none of them is.
    put(&settings, &format!("{:#}\n", line("echo other")))?;
    for (key, state) in [
        (&one, GalleryStepState::Waiting),
        (&two, GalleryStepState::Waiting),
    ] {
        let facts = details(&mut client, key)?;
        assert_eq!(step(&facts, SETTINGS)?.state, state);
    }
    Ok(())
}

/// A file that a step put there is in place below the line that a script of the entry adds.
/// Another entry adds one too: to write the file again would take that away, so it is asked.
#[test]
fn a_file_below_added_lines_is_in_place() -> Test {
    for has_notes in [false, true] {
        let mut host = Host::new()?;
        let notes_of = host.path("home/.claude/CLAUDE.md");
        put(&host.path("home/.claude/mine"), "x")?;
        if has_notes {
            put(&notes_of, "mine\n")?;
        }
        let publish = |host: &mut Host, name: &str, recipe: &str| {
            let script = format!("{LOADS}echo {name} >> ~/.claude/CLAUDE.md\n");
            let recipe = format!("{RUNS}\n{recipe}");
            let files = [("install.sh", script.as_str()), ("C.md", "whole\n")];
            entry(host, name, &recipe, &files)
        };
        let copies = "```sh\ncp C.md ~/.claude/CLAUDE.md\n```\n";
        let one = publish(&mut host, "one", copies)?;
        let two = publish(&mut host, "two", "")?;
        let mut client = host.attach()?;
        // What a script wants of a file that was there comes with the second yes.
        let all_of = |host: &mut Host, mut client: Client, key: &str| -> Test<Client> {
            bring(&mut client, key)?;
            if let Ok(card) = install(&mut client, key) {
                approve(&mut client, key, &card)?;
            }
            host.attach()
        };
        client = all_of(&mut host, client, &one)?;
        let facts = details(&mut client, &one)?;
        let is_done = |step: &GalleryStep| step.state == GalleryStepState::Done;
        assert!(facts.approved, "{:?}", facts.steps);
        assert!(facts.steps.iter().all(is_done), "{:?}", facts.steps);
        let text = read(&notes_of);
        assert!(text.starts_with("whole\n"), "{text}");
        (client, _) = again(&mut host, client, &one)?;
        assert_eq!(read(&notes_of), text);

        client = all_of(&mut host, client, &two)?;
        let text = read(&notes_of);
        assert!(
            text.starts_with("whole\n") && text.ends_with("two\n"),
            "{text}"
        );
        let facts = details(&mut client, &two)?;
        assert!(facts.steps.iter().all(is_done), "{:?}", facts.steps);
        let card = install(&mut client, &one)?;
        let asks = step(&card.facts, "~/.claude/CLAUDE.md")?;
        assert_eq!(asks.state, GalleryStepState::Asks, "{asks:?}");
        assert!(asks.difference.contains("-two"), "{asks:?}");
        assert_eq!(read(&notes_of), text);

        for key in [&one, &two] {
            remove(&mut client, key)?;
            client = host.attach()?;
        }
        assert_eq!(notes_of.exists(), has_notes);
        assert!(!has_notes || read(&notes_of) == "mine\n");
    }
    Ok(())
}

/// Two entries have a mod of one name. The second one gets another one, and that stands on
/// its card, in the settings and on the card of each update.
#[test]
fn the_card_names_what_will_be_written() -> Test {
    let mut host = Host::new()?;
    let publish = |host: &mut Host, name: &str, word: &str| {
        let command = "sh ~/.config/herdr-app/mods/notes/hook.sh";
        let hook = json!({"hooks": {"Stop": [{"hooks": [
            {"type": "command", "command": command}
        ]}]}});
        let main = format!("export default '{word}'");
        let hook_text = format!("echo {name}\n");
        let recipe = adds(&hook);
        let files = [
            ("mods/notes/main.js", main.as_str()),
            (
                "mods/notes/mod.json",
                "{\"title\": \"Notes\", \"place\": \"none\", \"overlay\": {\"width\": 400}}",
            ),
            ("mods/notes/hook.sh", &hook_text),
            ("RECIPE.md", &recipe),
        ];
        host.publish("mods", &format!("{name}/notes"), &files)
    };
    let one = publish(&mut host, "me", "one")?;
    let two = publish(&mut host, "you", "two")?;
    let settings = host.path("home/.claude/settings.json");
    let mut client = host.attach()?;
    // The name of the second one was free when it was asked for the first time.
    let early = install(&mut client, &two)?;
    let named = |facts: &GalleryFacts, name: &str| -> Test<bool> {
        let text = &step(facts, SETTINGS)?.difference;
        Ok(text.contains(&format!("/mods/{name}/hook.sh")))
    };
    assert!(named(&early.facts, "notes")?);
    bring(&mut client, &one)?;
    assert!(
        approve(&mut client, &two, &early).is_err(),
        "another card was approved"
    );
    let card = install(&mut client, &two)?;
    assert!(named(&card.facts, "notes-you")? && !named(&card.facts, "notes")?);
    approve(&mut client, &two, &card)?;
    let text = read(&settings);
    for name in ["notes", "notes-you"] {
        assert!(text.contains(&format!("/mods/{name}/hook.sh")), "{text}");
    }
    let facts = details(&mut client, &two)?;
    assert!(facts.approved && named(&facts, "notes-you")?);

    // It keeps its name while the other one is away.
    let stop = |key: &str| GalleryAsk::Stop {
        key: Some(key.to_owned()),
    };
    for key in [&one, &two] {
        notes(client.gallery(stop(key))?.0)?;
        client = host.attach()?;
    }
    let ask = GalleryAsk::Start {
        key: Some(two.clone()),
    };
    notes(client.gallery(ask)?.0)?;
    assert!(host.app("mods/notes-you/hook.sh").exists());
    assert!(read(&settings).contains("/mods/notes-you/hook.sh"));

    publish(&mut host, "you", "two, newer")?;
    host.forget_index()?;
    let mut client = host.attach()?;
    assert!(item(&mut client, &two)?.update);
    let card = install(&mut client, &two)?;
    let hook = step(&card.facts, SETTINGS)?;
    assert!(hook.why.contains("has the same there"), "{hook:?}");
    approve(&mut client, &two, &card)?;
    assert!(read(&host.app("mods/notes-you/main.js")).contains("newer"));
    Ok(())
}
