use std::{error::Error, fs, os::unix::fs::PermissionsExt};

use super::*;
use crate::places::WINDOW;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// A stand-in for `yebisu-window`: it runs the `main.js` it shall check, which is
/// a shell script here.
fn places(root: &Path) -> Test<Places> {
    let parts = root.join("parts");
    fs::create_dir_all(&parts)?;
    let window = parts.join(WINDOW);
    let script = "#!/bin/sh\n[ \"$1\" = check ] || exit 9\n. \"$2/main.js\"\n";
    fs::write(&window, script)?;
    fs::set_permissions(&window, fs::Permissions::from_mode(0o755))?;
    Ok(Places {
        home: root.join("person"),
        state: root.join("state"),
        app: root.join("app"),
        parts,
    })
}

#[test]
fn untried_code_sees_nothing_of_the_person() -> Test {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(isolation) = Isolation::find(&path) else {
        eprintln!("skipped: no bubblewrap here, or it may not make namespaces");
        return Ok(());
    };
    let root = tempfile::tempdir()?;
    let places = places(root.path())?;
    fs::create_dir_all(&places.home)?;
    let secret = places.home.join("secret");
    fs::write(&secret, "x")?;
    let folder = root.path().join("try");
    let target = folder.join(".config/yebisu/herdr-app/mods/clock");
    fs::create_dir_all(&target)?;
    let run = |script: &str| -> Result<std::result::Result<(), String>> {
        fs::write(target.join("main.js"), script)?;
        isolation.check(&places, &folder, &target)
    };
    assert_eq!(run("test -d \"$HERDR_APP_HOME/mods/clock\"")?, Ok(()));
    assert!(run(&format!("test -e {}", secret.display()))?.is_err());
    let says = "echo 'WARN  a: b' >&2; echo 'no such thing' >&2; exit 1";
    assert_eq!(run(says)?, Err("no such thing".to_owned()));
    // One interface, the loopback.
    assert_eq!(run("test $(tail -n +3 /proc/net/dev | wc -l) = 1")?, Ok(()));
    // It can write into its own folder only.
    assert!(run("test -w /usr")?.is_err());
    assert_eq!(run("touch \"$HOME/mine\"")?, Ok(()));
    assert!(folder.join("mine").exists());
    Ok(())
}

#[test]
fn a_program_of_the_person_gets_the_folder_and_the_command() -> Test {
    let root = tempfile::tempdir()?;
    let places = places(root.path())?;
    let program = root.path().join("cage");
    let script = "#!/bin/sh\necho \"$1\" > \"$1/seen\"\nshift\nexec \"$@\"\n";
    fs::write(&program, script)?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    let folder = root.path().join("try");
    let target = folder.join(".config/yebisu/herdr-app/mods/clock");
    fs::create_dir_all(&target)?;
    fs::write(target.join("main.js"), "test -n \"$HOME\"")?;
    let isolation = Isolation::Named(program);
    assert_eq!(isolation.check(&places, &folder, &target)?, Ok(()));
    let seen = fs::read_to_string(folder.join("seen"))?;
    assert_eq!(Path::new(seen.trim()), folder);
    Ok(())
}
