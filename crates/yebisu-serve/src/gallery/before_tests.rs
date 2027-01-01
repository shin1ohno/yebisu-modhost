use std::error::Error;

use serde_json::json;

use super::*;

type Test<T = ()> = Result<T, Box<dyn Error>>;

#[test]
fn a_hook_is_compared_with_the_one_that_it_replaces() -> Test {
    let root = tempfile::tempdir()?;
    let (own, path) = (root.path().join("own"), root.path().join("settings.json"));
    fs::create_dir_all(&own)?;
    let hook =
        |command: &str| json!({"Stop": [{"hooks": [{"type": "command", "command": command}]}]});
    let mut journal = Journal::open(&own)?;
    for command in ["stays", "goes", "goes too"] {
        journal.settle(&path, Kind::Hooks, &hook(command))?;
    }
    let all = ["comes", "stays", "comes too", "new"].map(hook);
    let before = |at| setting(&journal, &path, Kind::Hooks, &all, at);
    assert_eq!(before(1), Before::Same);
    assert_eq!(before(3), Before::Nothing);
    for (at, old, new) in [(0, "goes", "comes"), (2, "goes too", "comes too")] {
        let Before::Other(text) = before(at) else {
            return Err("no difference".into());
        };
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (sign, command) in [('-', old), ('+', new)] {
            let is_it = |line: &&str| line.starts_with(sign) && line.contains(command);
            assert!(lines.iter().any(is_it), "{command}: {text}");
        }
    }
    // The line of a status line is another kind.
    let line = setting(&journal, &path, Kind::StatusLine, &all, 0);
    assert_eq!(line, Before::Nothing);
    Ok(())
}

#[test]
fn a_folder_is_compared_file_by_file() -> Test {
    let root = tempfile::tempdir()?;
    let (own, new) = (root.path().join("own"), root.path().join("new"));
    let old = own.join("files/skill");
    for (path, text) in [
        (old.join("SKILL.md"), "one\n"),
        (old.join("same/a"), "a"),
        (old.join("gone"), "g"),
        (new.join("SKILL.md"), "two\n"),
        (new.join("same/a"), "a"),
        (new.join("come.sh"), "c"),
    ] {
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        fs::write(path, text)?;
    }
    let mut journal = Journal::open(&own)?;
    assert_eq!(
        folder(&journal, &old, &new),
        Before::Nothing,
        "it is not there"
    );
    journal.link(&root.path().join("home/skill"), &old)?;
    let text = " SKILL.md:\n-one\n+two\n come.sh is new:\n+c\n gone goes:\n-g";
    assert_eq!(folder(&journal, &old, &new), Before::Other(text.to_owned()));
    assert_eq!(folder(&journal, &old, &old), Before::Same);
    fs::write(new.join("SKILL.md"), b"\xff")?;
    assert_eq!(folder(&journal, &old, &new), Before::Unshown);
    Ok(())
}
