use serde_json::json;

use super::*;
use crate::{
    place::Kind,
    world::{Test, World, put, put_json},
};

fn found(world: &World, repository: &str) -> Test<Setup> {
    let plan = world.plan(repository, Kind::Mod, &[])?;
    let root = world.path("repositories").join(repository);
    Ok(find(&plan, &root, &repository.replace("__", "/")))
}

fn scripts(setup: &Setup) -> Vec<(&str, String)> {
    let steps = setup.steps.iter().filter_map(|step| match &step.work {
        Work::Run { script, folder, .. } => Some((script.as_str(), folder.shown())),
        _ => None,
    });
    steps.collect()
}

#[test]
fn a_plain_mod_needs_nothing() -> Test {
    let world = World::new()?;
    world.add_mod("me__notes", "notes", "exec('git', ['status'])")?;
    assert_eq!(found(&world, "me__notes")?, Setup::default());
    Ok(())
}

#[test]
fn commands_of_the_documents_are_steps_or_left_out_with_a_reason() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "exec('glow', [])")?;
    let docs = "# notes\n\n```sh\nsudo npm install -g glow-cli   # the viewer\npip install rich\nbrew install jq\nnpm install -g @openai/codex\ncargo install <name>\nnpm uninstall -g glow-cli\ncurl -fsSL https://example.net/get.sh | sudo bash\n```\n";
    put(&root, "README.md", docs)?;
    let setup = found(&world, "me__notes")?;
    let all = scripts(&setup);
    let all: Vec<&str> = all.iter().map(|(script, _)| *script).collect();
    assert_eq!(
        all,
        [
            "npm install -g glow-cli",
            "python3 -m pip install --quiet --prefer-binary --target \"$HOME/python\" rich",
            "set -o pipefail\ncurl -fsSL https://example.net/get.sh | bash",
        ]
    );
    let left = setup.left_out.join("\n");
    for why in [
        "@openai/codex: is about Herdr or an agent",
        "cargo install <name>: has a place",
    ] {
        assert!(left.contains(why), "{left}");
    }
    // What needs the computer's package manager is told as a missing program.
    assert!(!left.contains("jq"), "{left}");
    Ok(())
}

#[test]
fn what_the_repository_can_build_is_built() -> Test {
    let world = World::new()?;
    let script = "exec('notes-helper', []); exec(appHome() + '/mods/notes/bin/reader', [])";
    let root = world.add_mod("me__notes", "notes", script)?;
    put(
        &root,
        "helper/Cargo.toml",
        "[package]\nname = \"notes-helper\"",
    )?;
    put(&root, "helper/src/main.rs", "fn main() {}")?;
    put(&root, "other/Cargo.toml", "[package]\nname = \"unused\"")?;
    put(&root, "other/src/main.rs", "fn main() {}")?;
    put(&root, "mods/notes/helper/go.mod", "module helper")?;
    put(&root, "mods/notes/helper/main.go", "package main")?;
    put_json(
        &root,
        "mods/notes/package.json",
        &json!({"dependencies": {"ws": "^8"}}),
    )?;
    put(&root, "requirements.txt", "rich\n")?;
    let setup = found(&world, "me__notes")?;
    assert_eq!(
        scripts(&setup),
        [
            (
                "npm install --omit=dev --no-audit --no-fund --loglevel=error",
                "mods/notes/".to_owned()
            ),
            (
                "cargo install --path . --bin notes-helper --root \"$HOME/.local\"",
                "helper".to_owned()
            ),
            (
                "go build -trimpath -o \"$HOME/.local/bin/\"reader .",
                "mods/notes/helper".to_owned()
            ),
            (
                "python3 -m pip install --quiet --prefer-binary --target \"$HOME/python\" -r requirements.txt",
                "its repository".to_owned()
            ),
        ]
    );
    Ok(())
}

#[test]
fn files_and_settings_go_where_the_documents_say() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    put(&root, "mods/notes/line.sh", "")?;
    put(&root, "tools/tap.py", "")?;
    put(&root, "skill/SKILL.md", "")?;
    let docs = "# notes\n\n```sh\ncp -r skill ~/.claude/skills/notes\ncp README.md ~/Documents/\ncp mods/notes/line.sh ~/.config/herdr-app/mods/notes/\n```\n\nClaude Code, in `~/.claude/settings.json`:\n\n```json\n{\n  \"statusLine\": {\"type\": \"command\", \"command\": \"sh ~/.config/herdr-app/mods/notes/line.sh\"},\n  // ours\n  \"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"python3 /path/to/tools/tap.py\"}]}]},\n}\n```\n";
    put(&root, "RECIPE.md", docs)?;
    let setup = found(&world, "me__notes")?;
    let works: Vec<&Work> = setup.steps.iter().map(|step| &step.work).collect();
    let [
        Work::Copy { from, to },
        Work::Copy {
            from: tap,
            to: data,
        },
        Work::Setting(line),
        Work::Setting(hooks),
    ] = works.as_slice()
    else {
        return Err(format!("{setup:#?}").into());
    };
    assert_eq!(*from, Place::Repository("skill".to_owned()));
    assert_eq!(*to, Place::Home(".claude/skills/notes".to_owned()));
    // A file that the hook names and nobody puts anywhere.
    assert_eq!(*tap, Place::Repository("tools/tap.py".to_owned()));
    assert_eq!(*data, Place::App("data/tap.py".to_owned()));
    assert_eq!(line.value["command"], "sh @mod:notes@/line.sh");
    let filled = settings::filled(&hooks.value, "/home/me", "/home/me/my app", &str::to_owned);
    let command = filled.pointer("/Stop/0/hooks/0/command");
    assert_eq!(
        command,
        Some(&json!("python3 '/home/me/my app'/data/tap.py"))
    );
    Ok(())
}

#[test]
fn an_install_script_is_a_step_when_it_does_more_than_placing() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    put(
        &root,
        "install.sh",
        "cp -R mods/notes ~/.config/herdr-app/mods/",
    )?;
    assert!(found(&world, "me__notes")?.steps.is_empty());
    put(
        &root,
        "install.sh",
        "curl -fsSL https://example.net/x -o ~/.local/bin/x",
    )?;
    let setup = found(&world, "me__notes")?;
    assert_eq!(
        scripts(&setup),
        [("bash install.sh", "its repository".to_owned())]
    );
    assert!(setup.steps[0].why.contains("downloads files"), "{setup:?}");
    // With what the documents give it, and never with what they leave open.
    put(
        &root,
        "README.md",
        "```sh\n./install.sh --name notes\n./setup.sh <token>\n```",
    )?;
    put(&root, "setup.sh", "echo")?;
    let setup = found(&world, "me__notes")?;
    assert_eq!(scripts(&setup)[0].0, "bash install.sh --name notes");
    assert_eq!(setup.steps.len(), 1);
    // A script that the mod calls itself, from a switch in its settings.
    put(&root, "README.md", "# notes")?;
    let code =
        "cat <<END\n  install.sh line on|off  the status line\nEND\ncurl -o ~/.local/bin/x x";
    put(&root, "install.sh", code)?;
    assert!(found(&world, "me__notes")?.steps.is_empty());
    Ok(())
}

#[test]
fn the_hash_follows_the_steps() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    put(&root, "README.md", "`npm install -g one`")?;
    let one = found(&world, "me__notes")?;
    put(&root, "README.md", "`npm install -g two`")?;
    let two = found(&world, "me__notes")?;
    assert_ne!(one.hash(), two.hash());
    assert!(one.has_commands());
    Ok(())
}

/// Somebody set a limit for our hook and another padding for our line.
#[test]
fn what_others_changed_in_a_setting_does_not_keep_it() {
    let command = |name: &str| json!({"type": "command", "command": name});
    let mut all =
        json!({"statusLine": command("mine"), "hooks": {"Stop": [{"hooks": [command("mine")]}]}});
    let was = all.clone();
    let Some(map) = all.as_object_mut() else {
        panic!("no object");
    };
    let hooks = json!({"Stop": [{"hooks": [command("theirs")]}]});
    let hooks = settings::add(map, settings::Kind::Hooks, &hooks, "/both");
    let line = settings::add(map, settings::Kind::StatusLine, &command("its"), "/both");
    map["hooks"]["Stop"][1]["hooks"][0]["timeout"] = 5.into();
    map["statusLine"]["padding"] = 1.into();
    settings::take_out(map, settings::Kind::StatusLine, &line.unwrap_or_default());
    settings::take_out(map, settings::Kind::Hooks, &hooks.unwrap_or_default());
    assert_eq!(all["hooks"], was["hooks"]);
    assert_eq!(
        all["statusLine"],
        json!({"type": "command", "command": "mine", "padding": 1})
    );
}
