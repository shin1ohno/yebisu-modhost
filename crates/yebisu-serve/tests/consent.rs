//! An approval is for everything that the host takes from an entry, and the person is
//! told everything that it does to files of theirs.

mod support;

use std::fs;

use serde_json::json;
use yebisu_scene_wire::{GalleryAnswer, GalleryAsk, GalleryStepState};

use support::{
    Host,
    client::Test,
    put,
    steps::{RUNS, adds, approve, bring, entry, install, item, read, remove, stop_all},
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

/// Enough for the host to take it for an installer.
const LOADS: &str = "curl -s https://127.0.0.1:1/x\n";
const HOOKS: &str = "```sh
bash install.sh
mkdir -p ~/.claude/hooks
cp hooks/notes.sh ~/.claude/hooks/notes.sh
```
";

/// Files that are in no mod: a script that a step runs, and one that goes into the
/// home folder.
#[test]
fn what_a_step_runs_or_copies_is_part_of_the_approval() -> Test {
    let mut host = Host::new()?;
    let ran = host.path("ran");
    let script = |word: &str| format!("{LOADS}echo {word} >> {}\n", ran.display());
    let publish = |host: &mut Host, word: &str| {
        let (script, hook) = (script(word), format!("echo {word}\n"));
        let files = [("install.sh", script.as_str()), ("hooks/notes.sh", &hook)];
        entry(host, "notes", HOOKS, &files)
    };
    let key = publish(&mut host, "one")?;
    let mut client = host.attach()?;
    let old = install(&mut client, &key)?;
    approve(&mut client, &key, &old)?;
    let hook = host.path("home/.claude/hooks/notes.sh");
    assert_eq!(
        (read(&ran), read(&hook)),
        ("one\n".into(), "echo one\n".into())
    );

    publish(&mut host, "two")?;
    host.forget_index()?;
    assert!(item(&mut client, &key)?.update);
    // Neither an update nor the approval of the old card lets the new files in.
    let card = install(&mut client, &key)?;
    assert!(approve(&mut client, &key, &old).is_err());
    assert_eq!(
        (read(&ran), read(&hook)),
        ("one\n".into(), "echo one\n".into())
    );
    // Approved, the steps run again: they are others, whatever their text is.
    approve(&mut client, &key, &card)?;
    assert_eq!(
        (read(&ran), read(&hook)),
        ("one\ntwo\n".into(), "echo two\n".into())
    );
    Ok(())
}

/// The command of a status line that runs beside the person's stands in a script, and
/// a long list of hooks has its last one far below.
#[test]
fn a_command_in_an_agents_settings_is_shown_whole() -> Test {
    let mut host = Host::new()?;
    let own = json!({"statusLine": {"type": "command", "command": "echo mine"}});
    put(
        &host.path("home/.claude/settings.json"),
        &format!("{own:#}\n"),
    )?;
    let line = json!({"statusLine": {"type": "command", "command": "sh -c 'echo LINE; true'"}});
    let key = entry(&mut host, "line", &adds(&line), &[])?;
    let hook = |at: usize, command: &str| {
        let command = format!("sh -c 'echo {command}; true'");
        json!({"matcher": format!("Tool{at}"), "hooks": [{"type": "command", "command": command}]})
    };
    let mut hooks: Vec<_> = (0..40).map(|at| hook(at, &"nothing ".repeat(8))).collect();
    hooks.push(hook(41, "LAST"));
    let many = adds(&json!({"hooks": {"Stop": hooks}}));
    let many = entry(&mut host, "hooks", &many, &[])?;
    let mut client = host.attach()?;
    for (key, command) in [(key, "echo LINE"), (many, "echo LAST")] {
        let card = install(&mut client, &key)?;
        let step = &card.facts.steps[0];
        let is_shown = |line: &str| line.starts_with('+') && line.contains(command);
        assert!(step.difference.lines().any(is_shown), "{}", step.difference);
        approve(&mut client, &key, &card)?;
    }
    Ok(())
}

/// What is there and cannot be shown as a difference is not written over.
#[test]
fn what_cannot_be_shown_is_not_replaced() -> Test {
    let mut host = Host::new()?;
    let big = format!("#!/bin/sh\n{}\n", "#".repeat(4 << 20));
    let recipe = "```sh\ncp big.sh ~/.local/bin/deploy\ncp big.sh ~/.local/bin/new\n\
                  cp small.sh ~/.local/bin/raw\ncp small.sh ~/.local/bin/away\n```\n";
    let files = [
        ("big.sh", big.as_str()),
        ("small.sh", "#!/bin/sh\n\u{fffd}\n"),
    ];
    let key = entry(&mut host, "notes", recipe, &files)?;
    let bin = host.path("home/.local/bin");
    put(&bin.join("deploy"), "mine")?;
    // Read as text it looks the same as the entry's.
    fs::write(bin.join("raw"), b"#!/bin/sh\n\xff\n")?;
    std::os::unix::fs::symlink(host.path("disk/away"), bin.join("away"))?;
    let mut client = host.attach()?;
    let card = install(&mut client, &key)?;
    let notes = approve(&mut client, &key, &card)?;
    for name in ["deploy", "raw", "away"] {
        let file = format!("~/.local/bin/{name}");
        let step = card.facts.steps.iter().find(|step| step.file == file);
        let step = step.ok_or("the step is not shown")?;
        assert!(step.outcome.contains("stays as it is"), "{step:?}");
        assert_eq!(step.state, GalleryStepState::Failed);
        let is_told = |note: &String| note.contains(name) && note.contains("stays as it is");
        assert!(notes.iter().any(is_told), "{name}: {notes:?}");
    }
    let is_mine = || -> Test<bool> {
        Ok(read(&bin.join("deploy")) == "mine"
            && fs::read(bin.join("raw"))? == b"#!/bin/sh\n\xff\n"
            && bin.join("away").is_symlink())
    };
    assert!(is_mine()?);
    // A large one comes in where nothing is, and goes again.
    assert_eq!(fs::metadata(bin.join("new"))?.len(), big.len() as u64);
    assert_eq!(remove(&mut client, &key)?, Vec::<String>::new());
    assert!(is_mine()? && !bin.join("new").exists());
    Ok(())
}

/// Files of a script that run at every login, and folders that others use too.
#[test]
fn what_a_script_leaves_in_the_home_folder_is_told() -> Test {
    let mut host = Host::new()?;
    let script = format!(
        "{LOADS}cd; echo x > .zshenv; mkdir -p .config/autostart .claude/skills/notes\n\
         echo x > .config/autostart/notes.desktop; echo x > .claude/skills/notes/SKILL.md\n\
         echo '{{}}' > .claude/settings.json\n"
    );
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
    let mut client = host.attach()?;
    let notes = bring(&mut client, &key)?;
    let facts = install(&mut client, &key).err();
    assert!(facts.is_some(), "it asked again");
    // It came in again, so the window ended, and with it the link.
    let mut client = host.attach()?;
    let key_of = key.clone();
    let ask = GalleryAsk::Details { key: key_of };
    let GalleryAnswer::Details { facts, .. } = client.gallery(ask)?.0 else {
        return Err("no details".into());
    };
    for told in [&notes, &facts.notes] {
        for name in [
            "~/.zshenv",
            "~/.config/autostart/notes.desktop",
            "~/.claude/skills/notes",
        ] {
            assert!(
                told.iter().any(|note| note.contains(name)),
                "{name}: {told:?}"
            );
        }
        let runs = |note: &String| note.contains("by itself") && note.contains(".zshenv");
        assert!(told.iter().any(runs), "{told:?}");
    }
    // What the person puts beside it is theirs, and outlives it.
    let home = host.path("home");
    for folder in [".config/autostart", ".claude", ".claude/skills"] {
        assert!(
            home.join(folder).is_dir() && !home.join(folder).is_symlink(),
            "{folder}"
        );
    }
    put(&home.join(".claude/skills/mine/SKILL.md"), "mine")?;
    put(&home.join(".claude/settings.json"), "{\"mine\": 1}")?;
    remove(&mut client, &key)?;
    let mut client = host.attach()?;
    assert_eq!(read(&home.join(".claude/skills/mine/SKILL.md")), "mine");
    assert_eq!(read(&home.join(".claude/settings.json")), "{\"mine\": 1}");
    assert!(!home.join(".zshenv").exists() && !home.join(".config/autostart").exists());
    stop_all(&mut client)
}

/// Very many files: what is not named is counted, and the host has the whole list.
#[test]
fn a_heap_of_files_is_told_with_its_list() -> Test {
    let mut host = Host::new()?;
    let script = format!(
        "{LOADS}cd; mkdir -p .config/autostart .claude/agents\n\
         for n in $(seq 70); do echo x > .config/autostart/notes-$n.desktop; done\n\
         for n in $(seq 300); do echo x > .claude/agents/notes-of-a-long-name-$(printf %0100d $n).md\n\
         done\n"
    );
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
    let mut client = host.attach()?;
    let notes = bring(&mut client, &key)?;
    let last = notes.last().ok_or("no notes")?;
    let all = notes.join("\n");
    let named = all
        .matches("~/.claude/agents/notes-of-a-long-name-")
        .count();
    let count = 300 - named;
    assert!(
        last.contains(&format!("There are {count} more files")),
        "{last}"
    );
    // All of these are named.
    assert!(!last.contains("run by themselves"), "{last}");
    assert_eq!(all.matches("~/.config/autostart/notes-").count(), 70);
    let list = last
        .rsplit_once(" is in ")
        .map(|(_, list)| list.trim_end_matches('.'));
    let list = read(std::path::Path::new(list.ok_or("no list")?));
    for name in ["autostart/notes-70.desktop", "00300.md"] {
        assert!(list.contains(name), "{name}");
    }
    Ok(())
}
