use std::{error::Error, path::Path};

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn put(path: &Path, text: &str) -> Test {
    Ok(yebisu_gallery::write(path, text.as_bytes())?)
}

/// A script moved the usual folder away, which was a link here, and made a new one.
#[test]
fn a_folder_in_the_place_of_the_link_comes_to_the_rest() -> Test {
    let home = tempfile::tempdir()?;
    let home = home.path();
    put(&home.join(APP).join("data/a"), "a")?;
    put(&home.join(APP).join("keys.json"), "old")?;
    put(&home.join(USUAL).join("data/b"), "b")?;
    put(&home.join(USUAL).join("keys.json"), "new")?;
    bring_together(home)?;
    let read = |name: &str| fs::read_to_string(home.join(APP).join(name));
    assert_eq!(
        [read("data/a")?, read("data/b")?, read("keys.json")?],
        ["a", "b", "new"]
    );
    assert!(home.join(USUAL).symlink_metadata().is_err());
    // A link is left alone.
    std::os::unix::fs::symlink("yebisu/herdr-app", home.join(USUAL))?;
    bring_together(home)?;
    assert!(home.join(USUAL).is_symlink() && read("data/b")? == "b");
    Ok(())
}

#[test]
fn leavings_are_told_from_results() {
    for name in [
        "keys.json.bak",
        "backups",
        "x.tmp",
        ".lock",
        "a~",
        "stage-1",
        "mod-backups",
        "run.log",
        "keys.json.bak-20270102T030405Z",
        "backup-2027-01-02",
        "backup.1767312000",
        ".tmp-x8f2",
        "tmp.Xa81bQ9k2w",
    ] {
        assert!(is_leaving(name), "{name}");
    }
    for name in [
        "programs.json",
        "backgrounds",
        "template.json",
        "tools",
        "logo.png",
        "stages.json",
        "partners",
        "lock.svg",
        "folder-download-open.svg",
        "session-log.json",
        "old-map.png",
        "backup.sh",
        "temp.json",
        "part-1.js",
    ] {
        assert!(!is_leaving(name), "{name}");
    }
}
