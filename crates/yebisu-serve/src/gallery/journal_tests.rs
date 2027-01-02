use std::{error::Error, os::unix::fs::PermissionsExt};

use serde_json::json;

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// Everything below a folder with its text and rights, links as links.
fn seen(root: &Path) -> Test<Vec<(PathBuf, String, u32)>> {
    let mut out = Vec::new();
    let mut open = vec![root.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let about = path.symlink_metadata()?;
            let text = if about.is_symlink() {
                fs::read_link(&path)?.to_string_lossy().into_owned()
            } else if about.is_dir() {
                open.push(path.clone());
                String::new()
            } else {
                fs::read_to_string(&path)?
            };
            out.push((path, text, about.permissions().mode()));
        }
    }
    out.sort();
    Ok(out)
}

/// Takes everything back, and returns what the person hears about it.
fn undo(journal: &mut Journal) -> Test<Vec<String>> {
    let stayed = journal.take_back()?;
    Ok(stayed.iter().filter_map(|one| one.told(false)).collect())
}

const OLD: &str = "{\n    \"model\": \"x\",\n    \"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"mine\"}]}]},\n    \"statusLine\": {\"type\": \"command\", \"command\": \"my line\"}\n}";

#[test]
fn the_home_folder_is_as_before_to_the_last_space() -> Test {
    let root = tempfile::tempdir()?;
    let (home, own) = (root.path().join("home"), root.path().join("own"));
    fs::create_dir_all(home.join(".claude"))?;
    fs::write(home.join(".claude/settings.json"), OLD)?;
    fs::write(home.join("notes.txt"), "mine")?;
    // Nobody else may read these, before and after.
    let private = || fs::Permissions::from_mode(0o600);
    for name in [".claude/settings.json", "notes.txt"] {
        fs::set_permissions(home.join(name), private())?;
    }
    fs::create_dir_all(&own)?;
    fs::write(own.join("tool"), "#!/bin/sh\n")?;
    fs::set_permissions(own.join("tool"), fs::Permissions::from_mode(0o755))?;
    let before = seen(&home)?;

    let mut journal = Journal::open(&own)?;
    assert!(journal.link(&home.join(".local/bin/tool"), &own.join("tool"))?);
    assert!(!journal.link(&home.join("notes.txt"), &own.join("tool"))?);
    assert!(journal.put(
        &home.join(".config/new/tool"),
        &own.join("tool"),
        None,
        None
    )?);
    assert!(journal.put(
        &home.join("notes.txt"),
        &own.join("tool"),
        Some("mine"),
        None
    )?);
    let hooks = json!({"Stop": [{"hooks": [{"type": "command", "command": "theirs"}]}]});
    let settings = home.join(".claude/settings.json");
    assert!(journal.settle(&settings, Kind::Hooks, &hooks)?);
    let line = json!({"type": "command", "command": "their line"});
    assert!(journal.settle(&settings, Kind::StatusLine, &line)?);
    assert!(journal.settle(&home.join(".codex/hooks.json"), Kind::Hooks, &hooks)?);
    for path in [&settings, &home.join("notes.txt")] {
        assert_eq!(fs::metadata(path)?.permissions().mode() & 0o777, 0o600);
    }
    // Once is enough.
    assert!(!journal.settle(&settings, Kind::Hooks, &hooks)?);
    let text = fs::read_to_string(&settings)?;
    assert!(text.contains("mine") && text.contains("theirs"), "{text}");
    // Both status lines run, with the same input.
    let both = fs::read_to_string(own.join("both-status-lines.sh"))?;
    assert!(
        both.contains("{ my line\n}") && both.contains("{ their line\n}"),
        "{both}"
    );
    assert!(home.join(".local/bin/tool").is_symlink());
    let mode = fs::metadata(home.join(".config/new/tool"))?.permissions();
    assert_eq!(mode.mode() & 0o777, 0o755);

    // Another start of the program takes it back.
    let mut journal = Journal::open(&own)?;
    assert!(!journal.is_empty());
    assert_eq!(undo(&mut journal)?, Vec::<String>::new());
    assert_eq!(seen(&home)?, before);
    assert!(Journal::open(&own)?.is_empty());
    Ok(())
}

#[test]
fn what_others_changed_since_stays() -> Test {
    let root = tempfile::tempdir()?;
    let (home, own) = (root.path().join("home"), root.path().join("own"));
    fs::create_dir_all(&home)?;
    fs::create_dir_all(&own)?;
    fs::write(own.join("new"), "theirs")?;
    fs::write(home.join("file"), "mine")?;
    fs::write(home.join("settings.json"), OLD)?;
    let mut journal = Journal::open(&own)?;
    let (file, new) = (home.join("file"), own.join("new"));
    // Only over what the person saw.
    for other in [None, Some("other")] {
        assert!(journal.put(&file, &new, other, None).is_err());
    }
    assert_eq!(fs::read_to_string(&file)?, "mine");
    assert!(journal.put(&file, &new, Some("mine"), None)?);
    let hooks = json!({"Stop": [{"hooks": [{"type": "command", "command": "theirs"}]}]});
    journal.settle(&home.join("settings.json"), Kind::Hooks, &hooks)?;

    fs::write(home.join("file"), "mine again")?;
    let text = fs::read_to_string(home.join("settings.json"))?;
    let text = text.replace("\"x\"", "\"y\"");
    fs::write(home.join("settings.json"), text)?;
    let notes = undo(&mut journal)?;
    assert!(
        notes.len() == 1 && notes[0].contains("stays as it is"),
        "{notes:?}"
    );
    assert_eq!(fs::read_to_string(home.join("file"))?, "mine again");
    let text = fs::read_to_string(home.join("settings.json"))?;
    assert!(
        !text.contains("theirs") && text.contains("mine") && text.contains("\"y\""),
        "{text}"
    );
    Ok(())
}

/// What cannot be read is not written.
#[test]
fn settings_that_are_broken_are_left_alone() -> Test {
    let root = tempfile::tempdir()?;
    let path = root.path().join("settings.json");
    fs::write(&path, "{ // mine\n}")?;
    let mut journal = Journal::open(root.path())?;
    let hooks = json!({"Stop": [{"hooks": [{"type": "command", "command": "theirs"}]}]});
    assert!(journal.settle(&path, Kind::Hooks, &hooks).is_err());
    assert_eq!(fs::read_to_string(&path)?, "{ // mine\n}");
    Ok(())
}

/// One of another version of this program.
#[test]
fn a_journal_that_cannot_be_read_is_put_aside() -> Test {
    let root = tempfile::tempdir()?;
    let own = root.path().join("own");
    fs::create_dir_all(&own)?;
    fs::write(own.join("journal.json"), "[{\"file\": [1, 2]}]")?;
    assert!(Journal::open(&own).is_err());
    let aside = Journal::put_aside(&own)?;
    assert!(aside.exists() && Journal::open(&own)?.is_empty());
    Ok(())
}
