//! What an entry needs beside its files, over `attach`: it is shown, done once after
//! the approval, told when it fails, and taken back with the entry.

mod support;

use std::{fs, path::Path, time::Duration};

use support::{
    Host,
    client::{Client, Test},
    put,
};
use yebisu_scene_wire::{GalleryAnswer, GalleryAsk, GalleryFacts, GalleryStepState};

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

const ABOUT: (&str, &str) = (
    "mods/notes/mod.json",
    "{\"title\": \"Notes\", \"place\": \"none\", \"overlay\": {\"width\": 400}}",
);

const RECIPE: &str = "# Notes

Run its install script:

```sh
bash install.sh
```

Then build the rest:

```sh
cargo install no-such-crate-of-yebisu-tests
```

Add the hook to Claude Code, in `~/.claude/settings.json`:

```json
{\"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"sh ~/.config/herdr-app/mods/notes/hook.sh\"}]}]}}
```

Set `NOTES_TOKEN` to an API key of your account.
";

/// It counts its runs, installs a program and a skill, and adds to the settings.
const INSTALL: &str = "#!/bin/sh
set -e
echo run >> \"$0.runs\"
mkdir -p \"$HOME/.local/bin\" \"$HOME/.claude/skills/notes\"
printf '#!/bin/sh\\necho tool\\n' > \"$HOME/.local/bin/notes-tool\"
chmod +x \"$HOME/.local/bin/notes-tool\"
echo skill > \"$HOME/.claude/skills/notes/SKILL.md\"
echo made > \"$HOME/.config/herdr-app/made\"
sed -i.old 's/\"model\": \"x\"/\"model\": \"y\"/' \"$HOME/.claude/settings.json\"
rm -f \"$HOME/.claude/settings.json.old\"
echo 'of the script' >> \"$HOME/.claude/CLAUDE.md\"
echo 'of the script' >> \"$HOME/.zshrc\"
# As Go keeps what it downloads, and a folder of the same kind that stays.
for folder in go/pkg/mod/one .notes/closed; do
  mkdir -p \"$HOME/$folder\"
  echo file > \"$HOME/$folder/file\"
  chmod 555 \"$HOME/$folder\"
done
";

const SETTINGS: &str = "{\n    \"model\": \"x\"\n}\n";

fn publish(host: &mut Host) -> Test<String> {
    let script = "exec('notes-tool', []); const bin = `${HOME}/.local/bin/notes-tool`";
    let files = [
        ("mods/notes/main.js", script),
        ("mods/notes/hook.sh", "echo hook"),
        ("RECIPE.md", RECIPE),
        ("install.sh", INSTALL),
        ABOUT,
    ];
    host.publish("mods", "me/notes", &files)
}

/// The files and links in the home folder that are no business of Herdr's or ours.
fn seen(home: &Path) -> Test<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut open = vec![home.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let name = path.strip_prefix(home)?.to_string_lossy().into_owned();
            if [".local/state", ".config/herdr-app-ipad"].contains(&name.as_str()) {
                continue;
            }
            if path.is_dir() && !path.is_symlink() {
                open.push(path);
                out.push((name, "folder".to_owned()));
            } else {
                out.push((name, fs::read_to_string(&path).unwrap_or_default()));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn approval(client: &mut Client, key: &str) -> Test<Box<GalleryFacts>> {
    let key = key.to_owned();
    match client.gallery(GalleryAsk::Install { key })?.0 {
        GalleryAnswer::Approval { facts, needs, .. } => {
            // A client that knows no steps shows the sentences.
            for step in facts.steps.iter().filter(|step| !step.command.is_empty()) {
                assert!(
                    needs.iter().any(|need| need.contains(&step.command)),
                    "{needs:?}"
                );
            }
            Ok(facts)
        }
        other => Err(format!("it did not ask: {other:?}").into()),
    }
}

fn approve(client: &mut Client, key: &str, facts: &GalleryFacts) -> Test<Vec<String>> {
    let (key, hash) = (key.to_owned(), facts.hash.clone());
    match client.gallery(GalleryAsk::Approve { key, hash })?.0 {
        GalleryAnswer::Done { notes, .. } => Ok(notes),
        other => Err(format!("not done: {other:?}").into()),
    }
}

#[test]
fn steps_are_shown_done_once_and_taken_back() -> Test {
    let mut host = Host::new()?;
    let home = host.path("home");
    put(&home.join(".claude/settings.json"), SETTINGS)?;
    put(&home.join(".claude/CLAUDE.md"), "mine\n")?;
    put(&home.join(".zshrc"), "mine\n")?;
    let key = publish(&mut host)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let before = seen(&home)?;

    // Everything is shown before anything happens.
    let facts = approval(&mut client, &key)?;
    let commands: Vec<&str> = facts
        .steps
        .iter()
        .map(|step| step.command.as_str())
        .collect();
    assert_eq!(commands.first(), Some(&"bash install.sh"), "{commands:?}");
    assert!(
        commands
            .iter()
            .any(|one| one.contains("cargo install no-such-crate"))
    );
    let hook = facts
        .steps
        .iter()
        .find(|step| step.file == "~/.claude/settings.json");
    let hook = hook.ok_or("the hook is not shown")?;
    assert!(
        hook.difference.contains("+    \"hooks\""),
        "{}",
        hook.difference
    );
    assert!(
        hook.difference.contains("mods/notes/hook.sh"),
        "{}",
        hook.difference
    );
    assert!(
        facts.yours.iter().any(|line| line.contains("NOTES_TOKEN")),
        "{:?}",
        facts.yours
    );
    assert_eq!(seen(&home)?, before);

    let notes = approve(&mut client, &key, &facts)?;
    // The one that failed is told and holds nothing up.
    assert!(
        notes.iter().any(|note| note.contains("did not work")),
        "{notes:?}"
    );
    assert!(host.app("mods/notes/main.js").exists());
    let settings = || fs::read_to_string(home.join(".claude/settings.json"));
    assert!(settings()?.contains("hook.sh") && settings()?.contains("\"x\""));
    for name in [".local/bin/notes-tool", ".claude/skills/notes/SKILL.md"] {
        assert!(home.join(name).exists(), "{name}");
    }
    assert!(host.state("programs/notes-tool").exists());
    // What the script wants to change is asked for.
    assert!(
        notes.iter().any(|note| note.contains("wants to change")),
        "{notes:?}"
    );
    let more = approval(&mut client, &key)?;
    assert_ne!(more.hash, facts.hash);
    let asks: Vec<_> = more
        .steps
        .iter()
        .filter(|step| step.state == GalleryStepState::Asks)
        .collect();
    assert!(
        asks.len() == 2 && asks[1].difference.contains("\"y\""),
        "{asks:?}"
    );
    assert_eq!(asks[0].file, "~/.claude/CLAUDE.md");
    // The script saw what was there. What it did not see is never written over.
    let difference = &asks[0].difference;
    assert!(
        difference.contains("+of the script") && !difference.contains("-mine"),
        "{difference}"
    );
    assert!(
        notes
            .iter()
            .any(|note| note.contains(".zshrc was there already and stays")),
        "{notes:?}"
    );
    assert_eq!(fs::read_to_string(home.join(".zshrc"))?, "mine\n");
    let states: Vec<_> = more.steps.iter().map(|step| step.state).collect();
    assert_eq!(
        states[..2],
        [GalleryStepState::Done, GalleryStepState::Failed]
    );

    // The approval is for the difference that was shown. What is added is added to
    // what is there by then, the hook included.
    put(&home.join(".claude/CLAUDE.md"), "mine\nsince then\n")?;
    assert!(approve(&mut client, &key, &more).is_err());
    let more = approval(&mut client, &key)?;
    approve(&mut client, &key, &more)?;
    // It came in again, so the window ended, and with it the link.
    let mut client = host.attach()?;
    let all_in = || -> Test<bool> {
        let notes = fs::read_to_string(home.join(".claude/CLAUDE.md"))?;
        Ok(settings()?.contains("\"y\"")
            && settings()?.contains("hook.sh")
            && notes == "mine\nsince then\nof the script\n")
    };
    assert!(all_in()?, "{}", settings()?);

    // Stopped, nothing of it is left in the settings; started, it is back.
    let all = |stopped| GalleryAnswer::All { stopped };
    assert_eq!(client.gallery(GalleryAsk::Stop { key: None })?.0, all(true));
    assert_eq!(settings()?, SETTINGS);
    let notes = || fs::read_to_string(home.join(".claude/CLAUDE.md"));
    assert_eq!(notes()?, "mine\nsince then\n");
    assert!(!home.join(".local/bin/notes-tool").exists());
    let mut client = host.attach()?;
    assert_eq!(
        client.gallery(GalleryAsk::Start { key: None })?.0,
        all(false)
    );
    assert!(all_in()? && home.join(".local/bin/notes-tool").exists());

    let removed = client.gallery(GalleryAsk::Remove { key: key.clone() })?.0;
    assert!(matches!(removed, GalleryAnswer::Done { .. }), "{removed:?}");
    assert_eq!(notes()?, "mine\nsince then\n");
    put(&home.join(".claude/CLAUDE.md"), "mine\n")?;
    assert_eq!(seen(&home)?, before);
    assert_eq!(fs::read_dir(host.state("setups"))?.count(), 0);
    Ok(())
}

/// Another start of the program, and the same version once more.
#[test]
fn a_step_that_worked_never_runs_again() -> Test {
    let mut host = Host::new()?;
    put(&host.path("home/.claude/settings.json"), SETTINGS)?;
    let key = publish(&mut host)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let facts = approval(&mut client, &key)?;
    approve(&mut client, &key, &facts)?;
    host.command(&["stop"]).output()?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let more = approval(&mut client, &key)?;
    approve(&mut client, &key, &more)?;
    let text = fs::read_to_string(host.path("home/.claude/settings.json"))?;
    assert!(text.contains("\"y\""), "{text}");
    let setups = fs::read_dir(host.state("setups"))?;
    let folders: Vec<_> = setups.flatten().map(|entry| entry.path()).collect();
    let runs = fs::read_to_string(folders[0].join("work/install.sh.runs"))?;
    assert_eq!(runs, "run\n");
    Ok(())
}

/// Stop All ends a step that runs, and the entry is not loaded.
#[test]
fn stopping_ends_a_step() -> Test {
    let mut host = Host::new()?;
    let files = [
        ("mods/notes/main.js", "export default 1"),
        ("RECIPE.md", "```sh\nbash install.sh\n```"),
        (
            "install.sh",
            "mkdir -p ~/.local/bin; touch ~/.started; (sleep 300; touch ~/.late) & sleep 300",
        ),
        ABOUT,
    ];
    let key = host.publish("mods", "me/slow", &files)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let facts = approval(&mut client, &key)?;
    let (key, hash) = (key, facts.hash.clone());
    let ask = GalleryAsk::Approve { key, hash };
    client.send(yebisu_scene_wire::ClientControl::Gallery { id: 900, ask })?;
    let started = || {
        let setups = fs::read_dir(host.state("setups"))
            .into_iter()
            .flatten()
            .flatten();
        setups
            .into_iter()
            .any(|entry| entry.path().join("home/.started").exists())
    };
    while !started() {
        client.watch(Duration::from_millis(100))?;
    }
    let start = std::time::Instant::now();
    let stopped = client.gallery(GalleryAsk::Stop { key: None })?.0;
    assert_eq!(stopped, GalleryAnswer::All { stopped: true });
    assert!(
        start.elapsed() < Duration::from_secs(15),
        "{:?}",
        start.elapsed()
    );
    client.watch(Duration::from_secs(1))?;
    assert!(!host.app("mods/slow").exists() && !host.app("mods/notes").exists());
    Ok(())
}
