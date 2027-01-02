use std::{collections::BTreeMap, error::Error, fs};

use serde_json::json;
use yebisu_gallery::setup::settings::Kind;

use super::*;

type Test<T = ()> = Result<T, Box<dyn Error>>;

const NAMES: [&str; 7] = [
    "deploy",
    "both",
    "first",
    "large",
    "linked",
    "settings",
    "folder/in",
];
const SETTINGS: &str = "{\n  \"model\": \"x\"\n}\n";

/// Three entries that changed the same files of a person, one after the other.
fn world(root: &Path) -> Test<Vec<PathBuf>> {
    let home = root.join("home");
    fs::create_dir_all(&home)?;
    fs::write(home.join("deploy"), "mine\n")?;
    fs::write(home.join("settings"), SETTINGS)?;
    let mut all = Vec::new();
    for name in ["one", "two", "three"] {
        let own = root.join("setups").join(name);
        fs::create_dir_all(own.join("folder"))?;
        fs::write(own.join("folder/in"), name)?;
        fs::write(own.join("tool"), format!("{name}\n"))?;
        fs::write(own.join("large"), vec![b'x'; 5 << 20])?;
        let mut journal = Journal::open(&own)?;
        let old = fs::read_to_string(home.join("deploy"))?;
        journal.put(&home.join("deploy"), &own.join("tool"), Some(&old), None)?;
        let line = json!({"type": "command", "command": name});
        journal.settle(&home.join("settings"), Kind::StatusLine, &line)?;
        let hook = json!({"Stop": [{"hooks": [{"type": "command", "command": name}]}]});
        journal.settle(&home.join("settings"), Kind::Hooks, &hook)?;
        let old = fs::read_to_string(home.join("both")).ok();
        let old = old.as_deref();
        journal.put(&home.join("both"), &own.join("tool"), old, None)?;
        journal.link(&home.join("linked"), &own.join("tool"))?;
        journal.link(&home.join("folder"), &own.join("folder"))?;
        // The first one has a file there, and the links of the others wait for it.
        match name {
            "one" => journal.put(&home.join("first"), &own.join("tool"), None, None)?,
            _ => journal.link(&home.join("first"), &own.join("tool"))?,
        };
        if name == "two" {
            journal.put(&home.join("large"), &own.join("large"), None, None)?;
        }
        all.push(own);
    }
    Ok(all)
}

fn now(home: &Path) -> BTreeMap<&'static str, Option<Vec<u8>>> {
    NAMES
        .map(|name| (name, fs::read(home.join(name)).ok()))
        .into()
}

/// What is told before is what comes, for each of several entries, in each order, and
/// where the person changed something or took it away.
#[test]
fn what_will_be_there_is_told_before_the_entry_goes() -> Test {
    for edited in ["", "deploy", "both", "settings", "-"] {
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let root = tempfile::tempdir()?;
            let all = world(root.path())?;
            let home = root.path().join("home");
            if edited == "-" {
                fs::remove_file(home.join("deploy"))?;
                fs::remove_file(home.join("settings"))?;
            } else if !edited.is_empty() {
                let text = fs::read_to_string(home.join(edited))?;
                let text = text.replace("\"x\"", "\"y\"");
                let end = if edited == "settings" {
                    "\n"
                } else {
                    "mine too\n"
                };
                fs::write(home.join(edited), text + end)?;
            }
            for at in order {
                let person = Without::new(&all[at]);
                let before = now(&home);
                let told = NAMES.map(|name| {
                    let path = home.join(name);
                    let bytes = match person.at(&path) {
                        Ok(At::Nothing) => None,
                        Ok(At::Path(path)) => fs::read(path).ok(),
                        Ok(At::File(bytes)) => Some(bytes),
                        Err(error) => Some(error.to_string().into_bytes()),
                    };
                    assert_eq!(person.is_there(&path), bytes.is_some(), "{name}");
                    (name, bytes)
                });
                assert_eq!(now(&home), before, "looking changed something");
                Journal::open(&all[at])?.take_back()?;
                for (name, bytes) in now(&home) {
                    let is_told = told.contains(&(name, bytes));
                    assert!(is_told, "{name}, {edited:?} edited, {at} of {order:?}");
                }
            }
            if edited.is_empty() {
                assert_eq!(fs::read_to_string(home.join("settings"))?, SETTINGS);
                assert_eq!(fs::read_to_string(home.join("deploy"))?, "mine\n");
            }
        }
    }
    Ok(())
}
