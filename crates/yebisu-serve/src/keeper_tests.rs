use std::path::PathBuf;

use super::*;

fn process(id: i32, session: i32) -> Process {
    Process {
        id,
        parent: 1,
        started: "then".to_owned(),
        session,
        file: PathBuf::new(),
        is_core: false,
        terminal: None,
        is_marked: false,
        is_open: true,
    }
}

#[test]
fn what_left_a_terminal_is_told_from_what_left_a_mod() {
    let name = |id| BTreeSet::from([(id, "then".to_owned())]);
    let seen = Seen {
        persons: name(10),
        terminals: BTreeSet::from(["t1".to_owned()]),
        mods: name(20),
    };
    let says = |name: &str| Process {
        terminal: Some(name.to_owned()),
        ..process(30, 30)
    };
    let closed = |id| Process {
        is_open: false,
        ..process(id, id)
    };
    assert!(seen.is_persons(&process(10, 1)) && seen.is_persons(&process(30, 10)));
    assert!(seen.is_persons(&says("t1")) && !seen.is_persons(&says("x")));
    // A keeper of keys forbids looking at it. One that a mod was seen to start goes.
    assert!(seen.is_persons(&closed(30)) && !seen.is_persons(&closed(20)));
    assert!(!seen.is_persons(&process(30, 30)));
}
