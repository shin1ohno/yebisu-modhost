use serde_json::json;

use super::*;
use crate::world::{Test, put_json};

#[test]
fn a_chord_is_modifiers_and_a_key() {
    for good in [
        "cmd-k",
        "ctrl-shift-tab",
        "cmd--",
        "-",
        "cmd-k cmd-s",
        "f5",
        "Ctrl-A",
    ] {
        assert!(is_chord(good), "{good}");
    }
    for bad in [
        "",
        "hyper-k",
        "cmd-",
        "cmd-k-s",
        "ctrl-alt-shift-escape",
        "-a",
    ] {
        assert!(!is_chord(bad), "{bad}");
    }
}

#[test]
fn keys_come_in_beside_the_persons_and_go_out_again() -> Test {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("keys.json");
    let own = json!({"global": {"cmd-1": "tab.select:1"}, "terminal": {}});
    put_json(folder.path(), "keys.json", &own)?;
    let before = fs::read_to_string(&path)?;

    let wanted = json!({"global": {"cmd-1": "mod.open:notes", "cmd-9": "mod.open:notes", "hyper-x": "mod.open:notes"},
        "mod:notes": {"enter": "notes.save"}, "layout:cozy": {"cmd-2": "notes.next"}, "else": {"a": "b"}});
    let wanted: IndexMap<String, Dict> = serde_json::from_value(wanted)?;
    let mods = IndexMap::from([("notes".to_owned(), "notes-me".to_owned())]);
    let names = Names {
        mods: &mods,
        renames: Renames::new(&mods),
        layouts: &IndexMap::new(),
        window: Some("try-notes-me"),
        only_layout: None,
        shown: Vec::new(),
    };
    let mut notes = Vec::new();
    let (added, keys) = add(&Bindings::of(&path), &wanted, &names, "{}", &mut notes)?;
    let keys = keys.ok_or("no keys")?;
    let expected = json!({"global": {"cmd-1": "tab.select:1", "cmd-9": "mod.open:notes-me"}, "terminal": {},
        "mod:notes-me": {"enter": "notes-me.save"}, "layout:try-notes-me": {"cmd-2": "notes-me.next"}});
    assert_eq!(keys, expected);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert_eq!(added.keys.len(), 3);

    disk::write_json(&path, &keys)?;
    let record = Record {
        keys: added.keys,
        lent: added.lent,
        ..Record::default()
    };
    remove(&path, &record)?;
    assert_eq!(
        serde_json::from_str::<Value>(&fs::read_to_string(&path)?)?,
        own
    );
    assert_eq!(fs::read_to_string(&path)?.trim(), before.trim());
    Ok(())
}

#[test]
fn a_file_that_cannot_be_read_is_left_alone() -> Test {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("keys.json");
    fs::write(&path, "{broken")?;
    let wanted = IndexMap::from([("global".to_owned(), Dict::new())]);
    let none = IndexMap::new();
    let names = Names {
        mods: &none,
        renames: Renames::default(),
        layouts: &none,
        window: None,
        only_layout: None,
        shown: Vec::new(),
    };
    let mut notes = Vec::new();
    let (added, keys) = add(&Bindings::of(&path), &wanted, &names, "{}", &mut notes)?;
    assert!(added.keys.is_empty() && keys.is_none());
    assert_eq!(notes.len(), 1);
    Ok(())
}
