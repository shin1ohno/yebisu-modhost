use std::{error::Error, path::PathBuf, process::Command};

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn places(root: &Path) -> Places {
    Places {
        home: root.join("it's home"),
        state: root.join("it's home/state"),
        app: root.join("it's home/.config/yebisu/herdr-app"),
        parts: root.join("parts"),
    }
}

fn run(command: &str) -> Test<String> {
    let mut shell = Command::new("sh");
    shell.args(["-c", command]).env_clear();
    shell
        .env("PATH", "/usr/bin:/bin")
        .env("HERDR_APP_HOME", "/desktop");
    let out = shell.output()?;
    Ok(String::from_utf8([out.stdout, out.stderr].concat())?)
}

#[test]
fn a_command_finds_the_window_of_the_ipad() -> Test {
    let root = tempfile::tempdir()?;
    let places = places(root.path());
    prepare(&places)?;
    // The window's program, under the name that the host has for it.
    let program = places.herdr_program();
    put(
        &program,
        "#!/bin/sh\necho \"herdr $* in $HERDR_APP_HOME\"\n",
    )?;
    let app = places.app.display().to_string();
    for (command, said) in [
        ("printenv HERDR_APP_HOME", format!("{app}\n")),
        ("herdr-app do a 'b c'", format!("herdr do a b c in {app}\n")),
        (
            "A=1 sh -c 'echo \"$A $HERDR_APP_HOME\"'",
            format!("1 {app}\n"),
        ),
        (
            "true && echo \"$HERDR_APP_HOME\" | cat; echo \"it's\"",
            format!("{app}\nit's\n"),
        ),
    ] {
        let command = in_front(&places, command);
        assert_eq!(run(&command)?, said, "{command}");
        assert_eq!(in_front(&places, &command), command);
    }
    let herdr = quoted(&places.herdr_for_ipad().to_string_lossy());
    assert_eq!(
        run(&format!("{herdr} status"))?,
        format!("herdr status in {app}\n")
    );
    // With what it is started with, and its words as they are.
    let tool: PathBuf = root.path().join("a tool");
    put(
        &tool,
        "#!/bin/sh\necho \"$#\" \"$HERDR_APP_HOME\"; cat; exit 3\n",
    )?;
    let start = root.path().join("start");
    put(&start, &starter(&places, &tool))?;
    let said = run(&format!(
        "echo in | {} a 'b c'; echo $?",
        quoted(&start.to_string_lossy())
    ))?;
    assert_eq!(said, format!("2 {app}\nin\n3\n"));
    Ok(())
}

/// What the session starts at a login has no `HERDR_APP_HOME` at all.
#[test]
fn what_the_session_starts_is_started_for_the_ipad() {
    let places = Places {
        state: "/s".into(),
        ..places(Path::new("/a"))
    };
    let of = |name: &str, text: &str| in_service(&places, Path::new(name), text);
    for (name, text, new) in [
        (
            "a.service",
            "[Service]\nExecStart=-/usr/bin/python3 %h/a.py\nRestart=always\n",
            "[Service]\nExecStart=-/s/for-ipad /usr/bin/python3 %h/a.py\nRestart=always\n",
        ),
        (
            "a.desktop",
            "Name=A\nExec=sh a.sh",
            "Name=A\nExec=/s/for-ipad sh a.sh",
        ),
        (
            "a.plist",
            "<key>ProgramArguments</key>\n<array>\n<string>/bin/sh</string></array>",
            "<key>ProgramArguments</key>\n<array><string>/s/for-ipad</string>\n<string>/bin/sh</string></array>",
        ),
    ] {
        assert_eq!(of(name, text).as_deref(), Some(new));
        assert_eq!(of(name, new), None);
    }
    assert_eq!(of("a.sh", "Exec=sh a.sh"), None);
}

#[test]
fn without_the_windows_program_it_says_so() -> Test {
    let root = tempfile::tempdir()?;
    let places = places(root.path());
    prepare(&places)?;
    let said = run(&in_front(&places, "herdr-app do a"))?;
    assert!(
        said.contains("herdr-app") && said.contains("not found"),
        "{said}"
    );
    Ok(())
}

/// A mod's own code is run by the window. What needs Node or Bun is not, and an agent or a
/// terminal starts that.
#[test]
fn a_program_in_the_folder_of_a_mod_starts_herdrs_for_the_ipad() -> Test {
    let root = tempfile::tempdir()?;
    let places = places(root.path());
    let asks = "run(\"herdr-app\", [\"do\", \"a.b\"])";
    for (name, text, is_led) in [
        (
            "main.js",
            format!("import {{ run }} from \"herdr\";\n{asks}"),
            false,
        ),
        (
            "cli.js",
            format!("import {{ run }} from \"node:child_process\";\n{asks}"),
            true,
        ),
        ("lead.js", format!("#!/usr/bin/env bun\n{asks}"), true),
        (
            "old.js",
            format!("const {{ run }} = require('child_process');\n{asks}"),
            true,
        ),
        ("hook.mjs", asks.to_owned(), true),
        (
            "a.json",
            "{\"run\": [\"herdr-app\", \"do\"]}".to_owned(),
            false,
        ),
        ("README.md", "`herdr-app do a.b`".to_owned(), false),
    ] {
        let path = root.path().join(name);
        write(&path, text.as_bytes())?;
        let led = in_a_mod(&places, &path);
        assert_eq!(led.is_some(), is_led, "{name}: {led:?}");
    }
    Ok(())
}
