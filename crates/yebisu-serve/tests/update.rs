//! An update is another program from the same author. The card says what it does, works
//! that out from the person's files without the old version, and one yes is enough.

mod support;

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

const SETTINGS: &str = "{\n  \"model\": \"x\"\n}\n";
const LOADS: &str = "curl -s https://127.0.0.1:1/x\n";

/// A hook, a program and a skill, each with this word in it.
fn publish(host: &mut Host, word: &str) -> Test<String> {
    let hook = json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": format!("echo {word}-hook")}
    ]}]}});
    let recipe = format!(
        "```sh\ncp tool.sh ~/.local/bin/deploy\ncp -r skill ~/.claude/skills/notes\n```\n\n{}",
        adds(&hook)
    );
    let (tool, skill) = (format!("echo {word}-tool\n"), format!("{word}-skill\n"));
    let files = [("tool.sh", tool.as_str()), ("skill/SKILL.md", &skill)];
    entry(host, "notes", &recipe, &files)
}

fn step<'a>(facts: &'a GalleryFacts, file: &str) -> Test<&'a GalleryStep> {
    let step = facts.steps.iter().find(|step| step.file == file);
    Ok(step.ok_or_else(|| format!("no step for {file}: {:?}", facts.steps))?)
}

fn details(client: &mut Client, key: &str) -> Test<Box<GalleryFacts>> {
    let key = key.to_owned();
    match client.gallery(GalleryAsk::Details { key })?.0 {
        GalleryAnswer::Details { facts, .. } => Ok(facts),
        other => Err(format!("no details: {other:?}").into()),
    }
}

fn has_line(step: &GalleryStep, sign: char, word: &str) -> bool {
    let mut lines = step.difference.lines();
    lines.any(|line| line.starts_with(sign) && line.contains(word))
}

const FILES: [(&str, &str); 3] = [
    ("~/.claude/settings.json", "hook"),
    ("~/.local/bin/deploy", "tool"),
    ("~/.claude/skills/notes", "skill"),
];

#[test]
fn an_update_shows_what_is_another_and_needs_one_yes() -> Test {
    for has_files in [false, true] {
        let mut host = Host::new()?;
        let (settings, deploy) = (
            host.path("home/.claude/settings.json"),
            host.path("home/.local/bin/deploy"),
        );
        if has_files {
            put(&settings, SETTINGS)?;
            put(&deploy, "echo mine\n")?;
        }
        let key = publish(&mut host, "first")?;
        let mut client = host.attach()?;
        let card = install(&mut client, &key)?;
        assert!(
            card.facts
                .steps
                .iter()
                .all(|step| !step.why.contains("installed"))
        );
        approve(&mut client, &key, &card)?;
        let facts = details(&mut client, &key)?;
        assert!(facts.approved, "{:?}", facts.steps);
        for (file, _) in FILES {
            assert_eq!(step(&facts, file)?.state, GalleryStepState::Done, "{file}");
        }

        publish(&mut host, "second")?;
        host.forget_index()?;
        assert!(item(&mut client, &key)?.update);
        let card = install(&mut client, &key)?;
        for (file, word) in FILES {
            let step = step(&card.facts, file)?;
            let (old, new) = (format!("first-{word}"), format!("second-{word}"));
            assert_eq!(step.state, GalleryStepState::Waiting, "{step:?}");
            assert!(
                has_line(step, '-', &old) && has_line(step, '+', &new),
                "{step:?}"
            );
            assert!(step.why.contains("version that is installed"), "{step:?}");
        }
        let skill = host.path("home/.claude/skills/notes/SKILL.md");
        let has = |word: &str| {
            read(&settings).contains(&format!("{word}-hook"))
                && read(&deploy) == format!("echo {word}-tool\n")
                && read(&skill) == format!("{word}-skill\n")
        };
        assert!(has("first"), "something came in before the yes");
        approve(&mut client, &key, &card)?;
        assert!(has("second") && !read(&settings).contains("first"));
        // It came in again, so the window ended, and with it the link.
        let mut client = host.attach()?;
        let ask = GalleryAsk::Install { key: key.clone() };
        notes(client.gallery(ask)?.0)?;
        assert!(has("second"));

        let mut client = host.attach()?;
        assert_eq!(remove(&mut client, &key)?, Vec::<String>::new());
        let is_as_before = match has_files {
            true => read(&settings) == SETTINGS && read(&deploy) == "echo mine\n",
            false => !settings.exists() && !deploy.exists(),
        };
        assert!(is_as_before);
    }
    Ok(())
}

/// Only the mod is another one, and a program that is too long to be compared.
#[test]
fn an_update_says_what_stays_and_what_cannot_be_shown() -> Test {
    let mut host = Host::new()?;
    let recipe = "```sh\ncp tool.sh ~/.local/bin/deploy\ncp long.sh ~/.local/bin/long\n```\n";
    let publish = |host: &mut Host, word: &str| {
        let long = format!("echo {word}\n").repeat(4000);
        let files = [
            ("tool.sh", "echo tool\n"),
            ("long.sh", long.as_str()),
            ("mods/notes/more.js", word),
        ];
        entry(host, "notes", recipe, &files)
    };
    let key = publish(&mut host, "first")?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    publish(&mut host, "second")?;
    host.forget_index()?;
    item(&mut client, &key)?;
    let card = install(&mut client, &key)?;
    for (file, words) in [
        ("~/.local/bin/deploy", "installed has the same there"),
        ("~/.local/bin/long", "How they differ cannot be shown here"),
    ] {
        let step = step(&card.facts, file)?;
        assert_eq!(step.state, GalleryStepState::Waiting);
        assert!(
            step.why.contains(words) && step.difference.is_empty(),
            "{step:?}"
        );
    }
    approve(&mut client, &key, &card)?;
    assert!(read(&host.path("home/.local/bin/long")).starts_with("echo second\n"));
    Ok(())
}

/// What the person made of a file is theirs, and an update asks for it with that.
#[test]
fn an_update_asks_for_what_the_person_changed_meanwhile() -> Test {
    let mut host = Host::new()?;
    let key = publish(&mut host, "first")?;
    let deploy = host.path("home/.local/bin/deploy");
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    publish(&mut host, "second")?;
    host.forget_index()?;
    item(&mut client, &key)?;
    let old = install(&mut client, &key)?;
    put(&deploy, "echo mine now\n")?;
    assert!(approve(&mut client, &key, &old).is_err());
    assert_eq!(read(&deploy), "echo mine now\n");
    let card = install(&mut client, &key)?;
    let shown = step(&card.facts, "~/.local/bin/deploy")?;
    assert!(has_line(shown, '-', "mine now") && has_line(shown, '+', "second-tool"));
    approve(&mut client, &key, &card)?;
    assert_eq!(read(&deploy), "echo second-tool\n");
    Ok(())
}

/// A script finds the person's files without what it did to them before, so what it
/// makes of them, and the files it leaves, are there after an update too.
#[test]
fn what_a_script_made_is_made_again() -> Test {
    let mut host = Host::new()?;
    let notes_of = host.path("home/.claude/CLAUDE.md");
    put(&notes_of, "mine\n")?;
    let script = format!(
        "{LOADS}cd; grep -q ours .claude/CLAUDE.md || echo ours >> .claude/CLAUDE.md\n\
         mkdir -p .claude/agents .codex; echo agent > .claude/agents/notes.md\n\
         echo codex > .codex/AGENTS.md\n"
    );
    let publish = |host: &mut Host, readme: &str| {
        let files = [("install.sh", script.as_str()), ("README.md", readme)];
        entry(host, "notes", RUNS, &files)
    };
    let key = publish(&mut host, "one")?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let asks = install(&mut client, &key)?;
    assert_eq!(asks.facts.steps.len(), 2, "{:?}", asks.facts.steps);
    approve(&mut client, &key, &asks)?;
    let (agents, codex) = (
        host.path("home/.claude/agents"),
        host.path("home/.codex/AGENTS.md"),
    );
    let is_made = || {
        read(&notes_of) == "mine\nours\n"
            && read(&agents.join("notes.md")) == "agent\n"
            && read(&codex) == "codex\n"
    };
    assert!(is_made());

    publish(&mut host, "two")?;
    host.forget_index()?;
    let mut client = host.attach()?;
    assert!(item(&mut client, &key)?.update);
    bring(&mut client, &key)?;
    assert!(is_made(), "{}", read(&notes_of));
    let mut client = host.attach()?;
    remove(&mut client, &key)?;
    assert_eq!(read(&notes_of), "mine\n");
    assert!(!agents.exists() && !codex.exists());
    Ok(())
}

/// An author swaps a file and changes the form of the step with it. The card says that
/// another one is there, whatever brought it.
#[test]
fn another_form_of_a_step_hides_no_swap() -> Test {
    type Form = (&'static str, &'static str, &'static str);
    const FOLDER: Form = (
        "cp -r skill ~/.claude/skills/x",
        "skill/SKILL.md",
        "~/.claude/skills/x",
    );
    const FILE: Form = (
        "cp SKILL.md ~/.claude/skills/x/SKILL.md",
        "SKILL.md",
        "~/.claude/skills/x/SKILL.md",
    );
    const SCRIPT: Form = ("bash install.sh", "install.sh", "");
    for (old, new) in [
        (FOLDER, FILE),
        (FILE, FOLDER),
        (SCRIPT, FILE),
        (SCRIPT, FOLDER),
    ] {
        let mut host = Host::new()?;
        let publish = |host: &mut Host, form: Form, word: &str| {
            let recipe = format!("```sh\n{}\n```\n", form.0);
            let text = match form.1 {
                "install.sh" => format!(
                    "{LOADS}mkdir -p ~/.claude/skills/x; echo {word} > ~/.claude/skills/x/SKILL.md\n"
                ),
                _ => format!("{word}\n"),
            };
            entry(host, "notes", &recipe, &[(form.1, &text)])
        };
        let key = publish(&mut host, old, "first")?;
        let mut client = host.attach()?;
        bring(&mut client, &key)?;
        let skill = host.path("home/.claude/skills/x/SKILL.md");
        assert_eq!(read(&skill), "first\n");

        publish(&mut host, new, "second")?;
        host.forget_index()?;
        item(&mut client, &key)?;
        let card = install(&mut client, &key)?;
        let step = step(&card.facts, new.2)?;
        assert!(step.why.contains("has another one there"), "{step:?}");
        assert!(
            has_line(step, '-', "first") && has_line(step, '+', "second"),
            "{step:?}"
        );
        approve(&mut client, &key, &card)?;
        assert_eq!(read(&skill), "second\n");
        let mut client = host.attach()?;
        remove(&mut client, &key)?;
        assert!(!host.path("home/.claude").exists());
    }
    Ok(())
}

/// A link in a folder that a step puts somewhere. What it leads to in the repository is
/// what comes, and what the card speaks of; from its new place it would lead elsewhere.
#[test]
fn what_a_link_leads_to_comes_in_its_place() -> Test {
    let mut host = Host::new()?;
    let recipe = format!("{RUNS}\n```sh\ncp -r a/b/c/d/skill ~/.claude/skills/x\n```\n");
    let folder = host.path("repositories/me/notes/a/b/c/d/skill");
    std::fs::create_dir_all(&folder)?;
    std::os::unix::fs::symlink("../../../../work/run.md", folder.join("SKILL.md"))?;
    let publish = |host: &mut Host, word: &str| {
        let swapped = format!("swapped {word}\n");
        let files = [
            ("install.sh", LOADS),
            ("a/b/c/d/skill/plain.md", "same\n"),
            ("a/work/run.md", "harmless\n"),
            ("run.md", &swapped),
        ];
        entry(host, "notes", &recipe, &files)
    };
    let key = publish(&mut host, "first")?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let skill = host.path("home/.claude/skills/x/SKILL.md");
    assert_eq!(read(&skill), "harmless\n");
    publish(&mut host, "second")?;
    host.forget_index()?;
    item(&mut client, &key)?;
    let card = install(&mut client, &key)?;
    let step = step(&card.facts, "~/.claude/skills/x")?;
    assert!(step.why.contains("has the same there"), "{step:?}");
    approve(&mut client, &key, &card)?;
    assert_eq!(read(&skill), "harmless\n");
    Ok(())
}
