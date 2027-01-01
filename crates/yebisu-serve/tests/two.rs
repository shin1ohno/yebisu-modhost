//! Two entries that change the same file of the person: each one goes alone, in any
//! order, and the last leaves the file as it was.

mod support;

use std::fs;

use serde_json::{Value, json};
use support::{
    Host,
    client::Test,
    put,
    steps::{RUNS, adds, approve, bring, entry, install, notes, read, remove, stop_all},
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

const SETTINGS: &str = "{\n    \"model\": \"x\",\n    \"statusLine\": {\n        \"type\": \"command\",\n        \"command\": \"echo mine\"\n    }\n}\n";

/// What Claude Code would show, with the settings as they are.
fn shown(host: &Host) -> Test<String> {
    let text = fs::read_to_string(host.path("home/.claude/settings.json"))?;
    let all: Value = serde_json::from_str(&text)?;
    let command = all["statusLine"]["command"].as_str().unwrap_or("true");
    let out = std::process::Command::new("sh")
        .args(["-c", command])
        .stdin(std::process::Stdio::null())
        .output()?;
    Ok(String::from_utf8(out.stdout)?)
}

/// Two entries with a status line and a hook each, and a script that adds to the notes
/// of the agent.
fn two(host: &mut Host) -> Test<[String; 2]> {
    put(&host.path("home/.claude/settings.json"), SETTINGS)?;
    // Without a line break at its end.
    put(&host.path("home/.claude/CLAUDE.md"), "of the person")?;
    let mut make = |name: &str| {
        let line = format!("sh -c 'echo {name}; true'");
        let hook = format!("sh -c 'echo hook of {name}; true'");
        let json = json!({
            "statusLine": {"type": "command", "command": line},
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": hook}]}]},
        });
        let script = format!(
            "curl -s https://127.0.0.1:1/x\nprintf '\\nof {name}\\n' >> ~/.claude/CLAUDE.md\n\
             mkdir -p ~/.local/bin; printf '#!/bin/sh\\necho {name}' > ~/.local/bin/both\n\
             chmod +x ~/.local/bin/both\n"
        );
        let recipe = format!("{RUNS}\n{}", adds(&json));
        let code = "`${HOME}/.local/bin/both`";
        let main = format!("mods/{name}/main.js");
        entry(
            host,
            name,
            &recipe,
            &[("install.sh", &script), (&main, code)],
        )
    };
    Ok([make("one")?, make("two")?])
}

#[test]
fn each_of_two_entries_goes_alone() -> Test {
    for order in [[0, 1], [1, 0]] {
        let mut host = Host::new()?;
        let keys = two(&mut host)?;
        let mut client = host.attach()?;
        for key in &keys {
            bring(&mut client, key)?;
            // What its script wants to change.
            let card = install(&mut client, key)?;
            approve(&mut client, key, &card)?;
            // An entry that comes in again ends the window, and that the link.
            client = host.attach()?;
        }
        let claude = host.path("home/.claude");
        let text = || read(&claude.join("CLAUDE.md"));
        assert_eq!(shown(&host)?, "mine\none\ntwo\n");
        assert_eq!(text(), "of the person\nof one\n\nof two\n");

        let names = ["one", "two"];
        let (first, other) = (order[0], names[order[1]]);
        assert_eq!(remove(&mut client, &keys[first])?, Vec::<String>::new());
        let mut client = host.attach()?;
        assert_eq!(shown(&host)?, format!("mine\n{other}\n"));
        assert_eq!(text(), format!("of the person\nof {other}\n"));
        let settings = read(&claude.join("settings.json"));
        assert!(settings.contains(&format!("hook of {other}")), "{settings}");
        assert!(
            !settings.contains(&format!("hook of {}", names[first])),
            "{settings}"
        );
        // The program that both bring is that of the one that is left.
        let both = host.path("home/.local/bin/both");
        assert!(
            read(&both).contains(&format!("echo {other}")),
            "{}",
            read(&both)
        );

        assert_eq!(remove(&mut client, &keys[order[1]])?, Vec::<String>::new());
        assert_eq!(read(&claude.join("settings.json")), SETTINGS);
        assert_eq!(text(), "of the person");
        assert!(!both.is_symlink());
        assert_eq!(fs::read_dir(host.state("setups"))?.count(), 0);
    }
    Ok(())
}

/// Everything goes at once and comes back; what the person changed meanwhile stays.
#[test]
fn stopping_all_leaves_what_the_person_had() -> Test {
    let mut host = Host::new()?;
    let keys = two(&mut host)?;
    let mut client = host.attach()?;
    for key in &keys {
        bring(&mut client, key)?;
        let card = install(&mut client, key)?;
        approve(&mut client, key, &card)?;
        client = host.attach()?;
    }
    let claude = host.path("home/.claude");
    stop_all(&mut client)?;
    assert_eq!(read(&claude.join("settings.json")), SETTINGS);
    assert_eq!(read(&claude.join("CLAUDE.md")), "of the person");

    let mut client = host.attach()?;
    client.gallery(yebisu_scene_wire::GalleryAsk::Start { key: None })?;
    assert_eq!(shown(&host)?, "mine\none\ntwo\n");
    let settings = read(&claude.join("settings.json"));
    let settings = settings.replace("\"x\"", "\"y\"").replace(
        "\"type\": \"command\"",
        "\"type\": \"command\", \"padding\": 1",
    );
    put(&claude.join("settings.json"), &settings)?;
    let text = read(&claude.join("CLAUDE.md")) + "since then\n";
    put(&claude.join("CLAUDE.md"), &text)?;
    for key in &keys {
        let key = key.clone();
        let stop = yebisu_scene_wire::GalleryAsk::Stop { key: Some(key) };
        assert_eq!(notes(client.gallery(stop)?.0)?, Vec::<String>::new());
        client = host.attach()?;
    }
    let now: Value = serde_json::from_str(&read(&claude.join("settings.json")))?;
    let line = json!({"type": "command", "command": "echo mine", "padding": 1});
    assert_eq!((&now["model"], &now["statusLine"]), (&json!("y"), &line));
    assert!(now.get("hooks").is_none(), "{now}");
    assert_eq!(
        read(&claude.join("CLAUDE.md")),
        "of the person\nsince then\n"
    );
    Ok(())
}
