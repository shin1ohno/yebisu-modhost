use serde_json::json;

use super::*;
use crate::{
    place::Kind as Of,
    setup::Work,
    world::{Test, World, put},
};

/// What the setting of these documents is, by the command that they have and the one that
/// comes of it. The mod has a script `tap.sh`.
fn read(command: &str) -> Test<Result<String, Vec<String>>> {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    put(&root, "mods/notes/tap.sh", "")?;
    let line = json!({"statusLine": {"type": "command", "command": command}});
    put(
        &root,
        "RECIPE.md",
        format!("In `~/.claude/settings.json`:\n\n```json\n{line:#}\n```\n"),
    )?;
    let plan = world.plan("me__notes", Of::Mod, &[])?;
    let setup = crate::setup::find(&plan, &root, "me/notes");
    let mut steps = setup.steps.into_iter();
    let value = steps.find_map(|step| match step.work {
        Work::Setting(setting) => Some(setting.value),
        _ => None,
    });
    let command = value.and_then(|value| Some(value["command"].as_str()?.to_owned()));
    Ok(command.ok_or(setup.left_out))
}

fn added(mine: Option<&str>, command: &str) -> (String, Option<String>) {
    let mut all = Map::new();
    if let Some(mine) = mine {
        all.insert(
            "statusLine".to_owned(),
            json!({"type": "command", "command": mine}),
        );
    }
    let value = json!({"type": "command", "command": command});
    let added = add(&mut all, Kind::StatusLine, &value, "/own/both.sh");
    let command = all["statusLine"]["command"].as_str().unwrap_or_default();
    (command.to_owned(), added.and_then(|added| added.both))
}

/// However a document says it, the line of the person takes the place, or nothing does.
#[test]
fn the_persons_line_takes_the_place_that_a_document_leaves_open() -> Test {
    const TAP: &str = "~/.config/herdr-app/mods/notes/tap.sh";
    for (told, with, without) in [
        (
            "sh TAP -- <your current status line command>",
            "sh TAP -- OWN",
            "sh TAP",
        ),
        ("TAP <원래 상태줄 명령>", "TAP OWN", "TAP"),
        ("sh TAP [previous command]", "sh TAP OWN", "sh TAP"),
        (
            "sh TAP \"<your status line command>\"",
            "sh TAP 'OWN'",
            "sh TAP",
        ),
        (
            "sh TAP --then \"your-command --here\"",
            "sh TAP --then 'OWN'",
            "sh TAP",
        ),
        ("sh TAP --then <command>", "sh TAP --then 'OWN'", "sh TAP"),
        (
            "sh TAP --hide-in-herdr '<your command>'",
            "sh TAP 'OWN'",
            "sh TAP",
        ),
        ("sh TAP bunx -y <your status line>", "sh TAP OWN", "sh TAP"),
        ("sh TAP ...", "sh TAP OWN", "sh TAP"),
        // The author's own, as an example.
        (
            "sh TAP node ${CLAUDE_CONFIG_DIR:-$HOME/.claude}/hud/peers.mjs",
            "sh TAP OWN",
            "sh TAP",
        ),
        (
            "meter in -- ~/.claude/statusline.sh",
            "meter in -- OWN",
            "meter in",
        ),
        // Nothing is open, and a prompt is none of it.
        ("$ sh TAP --wide", "sh TAP --wide", "sh TAP --wide"),
    ] {
        let told = told.replace("TAP", TAP);
        let command = read(&told)?.map_err(|why| format!("{told}: {why:?}"))?;
        let command = command.replace("@mod:notes@/tap.sh", "TAP");
        let (here, script) = added(Some("mine | x"), &command);
        match with.contains("OWN") {
            true => {
                assert_eq!(here, with.replace("OWN", "sh /own/both.sh"), "{told}");
                let script = script.ok_or("no script")?;
                assert!(
                    script.ends_with("\nmine | x\n") && script.contains("unset HERDR_APP_HOME"),
                    "{script}"
                );
            }
            false => assert!(
                here == "sh /own/both.sh" && script.is_some_and(|script| script.contains(with))
            ),
        }
        assert_eq!(added(None, &command), (without.to_owned(), None), "{told}");
        // Once is enough.
        assert_eq!(added(Some(&here), &command), (here.clone(), None), "{told}");
    }
    Ok(())
}

/// What only the person can know is not written, and the card says so.
#[test]
fn what_else_is_open_is_left_out_with_its_reason() -> Test {
    for told in [
        "sh ~/.config/herdr-app/mods/notes/tap.sh --account <name>",
        "sh /path/to/<you>/line.sh",
        "<your command>",
        "cat ~/x | <your command>",
    ] {
        let why = read(told)?.err().ok_or_else(|| format!("{told} came in"))?;
        assert!(
            why.iter()
                .any(|why| why.contains("a status line for Claude Code")),
            "{told}: {why:?}"
        );
    }
    Ok(())
}
