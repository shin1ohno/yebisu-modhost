use std::{collections::BTreeMap, path::PathBuf};

use yebisu_gallery::{
    index::Listed,
    place::{Kind, Plan},
    scan::scan,
};

use super::*;

fn look() -> Look {
    let entry = Listed {
        key: "mods:me/tools/clock".to_owned(),
        kind: Kind::Mod,
        repository: "Me/tools".to_owned(),
        commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
        path: "clock".to_owned(),
        name: "Clock".to_owned(),
        blurb: String::new(),
        stars: 0,
        pushed: String::new(),
        layout_files: Vec::new(),
        mod_names: Vec::new(),
        picture: None,
    };
    Look {
        entry,
        plan: Plan::default(),
        hash: "abc".to_owned(),
        others: BTreeMap::new(),
        root: PathBuf::new(),
        setup: Default::default(),
        steps: String::new(),
    }
}

fn found(script: &str, tools: Vec<Tool>) -> Findable {
    Findable {
        findings: scan(script),
        tools,
        licence: "MIT".to_owned(),
    }
}

fn asked() -> Asked {
    Asked {
        hash: "abc".to_owned(),
        changes: BTreeSet::new(),
        steps: Vec::new(),
        is_approved: false,
        told: Vec::new(),
    }
}

#[test]
fn the_statement_says_that_nothing_holds_the_code() {
    let mut look = look();
    let said = statement(&look);
    for words in [
        "runs on this host as you",
        "no sandbox",
        "asked again",
        "Me",
    ] {
        assert!(said.contains(words), "{said}");
    }
    look.others.insert("you/parts".to_owned(), "f".repeat(40));
    assert!(statement(&look).contains("and that of you/parts"));
}

#[test]
fn needs_are_sentences() {
    let tool = Tool {
        name: "jq".to_owned(),
        command: "brew install jq".to_owned(),
        is_missing: true,
    };
    let script = "exec('git', []); fetch('https://api.example.net'); writeTextFile(a, b)";
    assert_eq!(
        needs(&look(), &found(script, vec![tool]), &[]),
        [
            "Starts programs of this host: git.",
            "Uses the network. Its code names api.example.net.",
            "Writes or removes files.",
            "Wants jq, which is not on this host. This installs it: brew install jq",
        ]
    );
    let nothing = needs(&look(), &found("render()", Vec::new()), &[]);
    assert_eq!(nothing.len(), 1);
}

#[test]
fn facts_name_the_source_and_never_hide_how_much_there_is() {
    let hosts = (0..300).map(|at| format!("'https://h{at}.example.net/'"));
    let hosts: Vec<String> = hosts.collect();
    let found = found(&hosts.join(","), Vec::new());
    let facts = facts(&look(), found, asked(), String::new());
    assert_eq!(
        facts.source,
        "https://github.com/Me/tools/tree/0123456789abcdef0123456789abcdef01234567/clock"
    );
    assert_eq!(facts.hosts.len(), MOST_ROWS);
    let last = facts.hosts.last().map(String::as_str);
    assert_eq!(last, Some("… and 221 more"));
    assert_eq!(facts.licence, "MIT");
}

#[test]
fn ways_have_names() {
    let opener = |open: &str, rule: &str, of: &str, name: Option<&str>| {
        let mut args = serde_json::Map::new();
        if let Some(name) = name {
            args.insert("name".to_owned(), name.into());
        }
        Opener {
            open: open.to_owned(),
            args,
            rule: rule.to_owned(),
            of: of.to_owned(),
            title: None,
            layout: None,
        }
    };
    let named = |open, rule, of, name| way(&opener(open, rule, of, name));
    let layout = named("layout.switch", "layout", "", Some("cozy"));
    assert_eq!(layout, "Layout cozy");
    let window = named("layout.switch", "1 dock", "clock", Some("try-clock"));
    assert_eq!(window, "In Herdr's window: clock");
    let dialog = named("mod.open", "2 overlay", "clock", Some("clock"));
    assert_eq!(dialog, "As a dialog: clock");
    let command = named("clock.start", "9 command", "clock", None);
    assert_eq!(command, "clock.start");
    assert!(is_command(&opener("a.b", "9 command", "a", None)));
}
