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
    let to = root.path().join("home/skill");
    let folder = |journal: &Journal, new: &Path, comes: &[&str]| {
        let comes = comes.iter().map(|name| to.join(name)).collect();
        files(journal, &to, &below(new), &comes)
    };
    let mut journal = Journal::open(&own)?;
    assert_eq!(
        folder(&journal, &new, &[]),
        Before::Nothing,
        "it is not there"
    );
    journal.link(&to, &old)?;
    let text = " SKILL.md:\n-one\n+two\n come.sh is new:\n+c";
    let goes = format!("{text}\n gone goes:\n-g");
    assert_eq!(folder(&journal, &new, &[]), Before::Other(goes));
    // Another step brings that one.
    assert_eq!(
        folder(&journal, &new, &["gone"]),
        Before::Other(text.to_owned())
    );
    assert_eq!(folder(&journal, &old, &[]), Before::Same);
    fs::write(new.join("SKILL.md"), b"\xff")?;
    assert_eq!(folder(&journal, &new, &[]), Before::Unshown);
    Ok(())
}

/// The files of a folder, as a step lists them.
fn below(folder: &Path) -> Files {
    let mut out = Files::new();
    let mut open = vec![folder.to_owned()];
    while let Some(at) = open.pop() {
        for one in fs::read_dir(at).into_iter().flatten().flatten() {
            let path = one.path();
            match path.is_dir() {
                true => open.push(path),
                false => {
                    let name = path.strip_prefix(folder).unwrap_or(&path);
                    out.insert(name.to_string_lossy().into_owned(), path.clone().into());
                }
            }
        }
    }
    out
}

/// A file, a folder around it, and what a script made are compared by what lies there.
#[test]
fn the_form_of_a_step_hides_nothing() -> Test {
    let root = tempfile::tempdir()?;
    let (own, to) = (root.path().join("own"), root.path().join("home/skill"));
    let (folder, file) = (root.path().join("new"), root.path().join("new/SKILL.md"));
    for (path, text) in [
        (own.join("v1/files/skill/SKILL.md"), "one\n"),
        (own.join("v1/home/skill/SKILL.md"), "one\n"),
        (own.join("v1/home/skill/state"), "s"),
        (own.join("SKILL.md"), "one\n"),
        (file.clone(), "two\n"),
    ] {
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        fs::write(path, text)?;
    }
    let none = BTreeSet::new();
    let alone: Files = [(String::new(), file.clone().into())].into();
    for form in ["v1/files/skill", "v1/home/skill", "SKILL.md"] {
        let mut journal = Journal::open(&own)?;
        match form {
            "SKILL.md" => {
                journal.put(&to.join("SKILL.md"), &own.join(form), None, None)?;
            }
            form => drop(journal.link(&to, &own.join(form))?),
        }
        let name = " SKILL.md:\n-one\n+two".to_owned();
        assert_eq!(
            files(&journal, &to, &below(&folder), &none),
            Before::Other(name),
            "{form}"
        );
        assert_eq!(
            files(&journal, &to.join("SKILL.md"), &alone, &none),
            Before::Other("-one\n+two".to_owned()),
            "{form}"
        );
        journal.take_back()?;
    }
    Ok(())
}

/// A link to a folder is not followed, so nobody knows that all of it is the same.
#[test]
fn what_nobody_looked_at_is_not_called_the_same() -> Test {
    let root = tempfile::tempdir()?;
    let (own, to) = (root.path().join("own"), root.path().join("home/skill"));
    let (old, new) = (own.join("v1/home/skill"), root.path().join("new"));
    for folder in [&old, &new] {
        fs::create_dir_all(folder)?;
        fs::write(folder.join("SKILL.md"), "one\n")?;
    }
    std::os::unix::fs::symlink("..", old.join("more"))?;
    let mut journal = Journal::open(&own)?;
    journal.link(&to, &old)?;
    let none = BTreeSet::new();
    assert_eq!(files(&journal, &to, &below(&new), &none), Before::Nothing);
    Ok(())
}

/// A script or a whole file brought the hook, and now a setting brings another one.
#[test]
fn a_hook_is_compared_whatever_brought_the_old_one() -> Test {
    for is_script in [false, true] {
        let root = tempfile::tempdir()?;
        let (own, path) = (root.path().join("own"), root.path().join("settings.json"));
        fs::create_dir_all(&own)?;
        let hook =
            |command: &str| json!({"Stop": [{"hooks": [{"type": "command", "command": command}]}]});
        let mine = json!({"hooks": hook("mine")}).to_string();
        let mut with_one = hook("mine");
        let list = with_one["Stop"].as_array_mut().ok_or("no list")?;
        list.extend(
            hook("one")["Stop"]
                .as_array()
                .into_iter()
                .flatten()
                .cloned(),
        );
        let made = json!({ "hooks": with_one }).to_string();
        fs::write(&path, &mine)?;
        fs::write(own.join("made"), &made)?;
        let mut journal = Journal::open(&own)?;
        let script = is_script.then_some([mine.as_str(), made.as_str()]);
        journal.put(&path, &own.join("made"), Some(&mine), script)?;
        let before = |all: &[Value]| setting(&journal, &path, Kind::Hooks, all, 0);
        assert_eq!(before(&[hook("one")]), Before::Same);
        let Before::Other(text) = before(&[hook("two")]) else {
            return Err("no difference".into());
        };
        assert!(
            text.contains("\"one\"") && text.contains("\"two\""),
            "{text}"
        );
        assert!(!text.contains("mine"), "{text}");
        // Once somebody took it out, it is not there.
        fs::write(&path, &mine)?;
        assert_eq!(
            setting(&journal, &path, Kind::Hooks, &[hook("two")], 0),
            Before::Nothing
        );
    }
    Ok(())
}
