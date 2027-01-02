use std::{collections::BTreeMap, error::Error, ffi::OsString, os::unix::fs::PermissionsExt};

use yebisu_gallery::{
    index::Listed,
    install::Names,
    place::{Kind, Plan},
    setup::Setup,
};

use super::*;
use crate::gallery::made::Left;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn look() -> Look {
    Look {
        entry: Listed {
            key: "mods:me/notes/".to_owned(),
            kind: Kind::Mod,
            repository: "me/notes".to_owned(),
            commit: String::new(),
            path: String::new(),
            name: "notes".to_owned(),
            blurb: String::new(),
            stars: 0,
            pushed: String::new(),
            layout_files: Vec::new(),
            mod_names: Vec::new(),
            picture: None,
        },
        plan: Plan::default(),
        hash: String::new(),
        others: BTreeMap::new(),
        root: PathBuf::new(),
        setup: Setup::default(),
        names: Names::from([("b".to_owned(), "b-me".to_owned())]),
    }
}

/// A version whose steps left these files, and what they say afterwards.
fn led(
    files: &[(&str, &str)],
    left: &[&str],
    programs: &[&str],
) -> Test<(Vec<String>, BTreeSet<String>, String)> {
    let root = tempfile::tempdir()?;
    let top = root.path().canonicalize()?;
    let places = Places {
        home: top.join("me"),
        state: top.join("me/state"),
        app: top.join("me").join(IPADS),
        parts: top.join("parts"),
    };
    let built = top.join("me/state/setups/a/b");
    let shown = |text: &str| {
        text.replace(&*built.to_string_lossy(), "BUILT")
            .replace(&*places.home.to_string_lossy(), "ME")
    };
    for (name, text) in files {
        let text = text.replace("BUILT", &built.to_string_lossy());
        let path = built.join(name);
        yebisu_gallery::write(&path, text.as_bytes())?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    let mut found = Found::default();
    for path in left {
        let (path, is_change) = ((*path).to_owned(), false);
        found.left.push(Left { path, is_change });
    }
    for name in programs {
        found
            .programs
            .insert((*name).to_owned(), built.join("home/.local/bin").join(name));
    }
    let runner = Runner::new(places.home.clone(), OsString::new(), None);
    let results = Results::new(&places, &runner, &built, &look(), &found);
    let apart = results.lead(&found)?;
    let mut out = Vec::new();
    for (name, _) in files {
        let path = built.join(name);
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o755);
        out.push(shown(&fs::read_to_string(path)?));
    }
    Ok((out, apart, shown(&places.for_ipad().to_string_lossy())))
}

#[test]
fn no_text_names_the_folder_of_the_steps() -> Test {
    let files = [
        (
            "home/.claude/hooks/a.sh",
            "cat BUILT/home/.config/yebisu/herdr-app/x; cd BUILT/home; BUILT/home/.claude/hooks/a.sh",
        ),
        // What only a program of the entry needs lies nowhere else.
        (
            "home/.local/bin/tool",
            "#!BUILT/home/.local/lib/venv/bin/python\nx = 'BUILT/home/.config/herdr-app'",
        ),
        (
            "work/lib.py",
            "APP = join(home, \".config\", \"herdr-app\")\nsh ~/.config/herdr-app/mods/b/x.sh ~/.config/herdr-app/mods/bc/x",
        ),
        (
            "home/.claude/skills/a/README.md",
            "See ~/.config/herdr-app and BUILT/home/.claude/skills/a/x",
        ),
    ];
    let (texts, _, _) = led(
        &files,
        &[".claude/hooks/a.sh", ".claude/skills/a"],
        &["tool"],
    )?;
    // The mod `b` is called `b-me` here.
    assert_eq!(
        texts,
        [
            "cat ME/.config/yebisu/herdr-app/x; cd ME; ME/.claude/hooks/a.sh",
            "#!BUILT/home/.local/lib/venv/bin/python\nx = 'ME/.config/yebisu/herdr-app'",
            "APP = join(home, \".config\", \"yebisu/herdr-app\")\nsh ~/.config/yebisu/herdr-app/mods/b-me/x.sh ~/.config/yebisu/herdr-app/mods/bc/x",
            "See ~/.config/herdr-app and ME/.claude/skills/a/x",
        ]
    );
    Ok(())
}

/// The script got a copy of the person's file, with a hook for the desktop app in it.
#[test]
fn what_the_person_had_in_a_file_stays_as_it_is() -> Test {
    let mine = "{\"type\": \"command\", \"command\": \"sh ~/.config/herdr-app/mods/mine/a.sh\"}";
    let seen = format!("{{\n  \"hooks\": {{\n    \"Stop\": [{{\"hooks\": [{mine}]}}]\n  }}\n}}\n");
    let theirs = "{\"type\": \"command\", \"command\": \"sh ~/.config/herdr-app/mods/a/b.sh\"}, {\"type\": \"command\", \"command\": \"true\"}";
    let made = seen.replace(mine, &format!("{mine}, {theirs}"));
    let notes = "Mine: ~/.config/herdr-app\n";
    let more = format!("{notes}Use ~/.config/herdr-app/mods/a and `herdr-app do a.b`.\n");
    let files = [
        ("seen/.claude/settings.json", seen.as_str()),
        ("home/.claude/settings.json", &made),
        ("seen/.claude/CLAUDE.md", notes),
        ("home/.claude/CLAUDE.md", &more),
    ];
    let (texts, _, front) = led(&files, &[], &[])?;
    assert_eq!(texts[0], seen);
    let value: Value = serde_json::from_str(&texts[1])?;
    let commands: Vec<&str> = (0..3)
        .filter_map(|at| {
            value
                .pointer(&format!("/hooks/Stop/0/hooks/{at}/command"))?
                .as_str()
        })
        .collect();
    assert_eq!(
        commands,
        [
            "sh ~/.config/herdr-app/mods/mine/a.sh".to_owned(),
            format!("{front} sh ~/.config/yebisu/herdr-app/mods/a/b.sh"),
            "true".to_owned(),
        ]
    );
    assert_eq!(
        texts[3],
        format!(
            "{notes}Use ~/.config/yebisu/herdr-app/mods/a and `ME/state/ipad/herdr-app do a.b`.\n"
        )
    );
    Ok(())
}

/// A script puts its status line in front of the person's, which is about the desktop app.
#[test]
fn what_starts_the_persons_line_leaves_that_as_it_is() -> Test {
    let line = |command: &str| {
        format!("{{\"statusLine\": {{\"type\": \"command\", \"command\": \"{command}\"}}}}")
    };
    let mine = "sh ~/.config/herdr-app/mods/mine/line.sh";
    let made = line(&format!("sh ~/.config/herdr-app/mods/a/tap.sh -- {mine}"));
    let files = [
        ("seen/.claude/settings.json", line(mine)),
        ("home/.claude/settings.json", made),
    ];
    let files = files.each_ref().map(|(name, text)| (*name, text.as_str()));
    let (texts, _, _) = led(&files, &[], &[])?;
    let value: Value = serde_json::from_str(&texts[1])?;
    let wanted = format!("sh ~/.config/yebisu/herdr-app/mods/a/tap.sh -- {mine}");
    assert_eq!(value["statusLine"]["command"], wanted);
    Ok(())
}

/// An agent starts a server by its words.
#[test]
fn a_server_of_an_agent_is_started_for_the_ipads_window() -> Test {
    let made =
        "{\"mcpServers\": {\"a\": {\"command\": \"node\", \"args\": [\"BUILT/home/.a/x.js\"]}}}";
    let (texts, _, front) = led(&[("home/.gemini/settings.json", made)], &[".a"], &[])?;
    let value: Value = serde_json::from_str(&texts[0])?;
    assert_eq!(
        value["mcpServers"]["a"],
        serde_json::json!({"command": front, "args": ["node", "ME/.a/x.js"]})
    );
    Ok(())
}

/// Those that talk to the window, and those that something in the home folder starts.
#[test]
fn programs_for_a_terminal_are_told_from_those_of_the_mods() -> Test {
    let files = [
        ("home/.local/bin/asks", "#!/bin/sh\nherdr-app do a.b"),
        ("home/.local/bin/told", "#!/bin/sh\ntrue"),
        ("home/.local/bin/hook", "#!/bin/sh\ntrue"),
        ("home/.local/bin/only", "#!/bin/sh\ntrue"),
        ("home/.local/bin/herdr-app", "#!/bin/sh\nexec herdr-app"),
        (
            "home/.claude/skills/a/SKILL.md",
            "Run `told list`, and not-only.",
        ),
        (
            "home/.claude/settings.json",
            "{\"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"BUILT/home/.local/bin/hook\"}]}]}}",
        ),
    ];
    let (texts, apart, front) = led(
        &files,
        &[".claude/skills/a"],
        &["asks", "told", "hook", "only"],
    )?;
    assert_eq!(
        apart.into_iter().collect::<Vec<_>>(),
        ["asks", "hook", "told"]
    );
    assert_eq!(texts[0], "#!/bin/sh\nME/state/ipad/herdr-app do a.b");
    assert!(
        texts[6].contains(&format!("{front} ME/.local/bin/hook")),
        "{}",
        texts[6]
    );
    Ok(())
}
