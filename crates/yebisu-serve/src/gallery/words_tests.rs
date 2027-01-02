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
        names: BTreeMap::new(),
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
fn a_folder_of_the_entry_is_named_once() {
    let paths = [
        "a/one", "b/c/1", "b/c/2", "b/c/d/3", "b/c/d/4", "b/x", "bc", "e/1",
    ];
    let paths = paths.map(str::to_owned);
    let folders = ["b/c", "b/c/d", "e"].map(str::to_owned);
    assert_eq!(
        grouped(&paths.each_ref(), &folders),
        ["a/one", "b/c (4 files)", "b/x", "bc", "e/1"]
    );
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

/// With very many files not each is named, but none is left out without a word.
#[test]
fn every_file_in_the_home_folder_is_named_or_counted() {
    let names = |word: &str, count: usize| -> Vec<String> {
        let all = 0..count;
        all.map(|at| format!("~/{word}/{at}-{}", "x".repeat(30)))
            .collect()
    };
    for (runs, others) in [
        (0, 0),
        (1, 0),
        (3, 40),
        (20, 7),
        (21, 500),
        (59, 500),
        (400, 1),
        (900, 3),
        (0, 900),
    ] {
        let (at_login, rest) = (names("runs", runs), names("other", others));
        let told = told(&at_login, &rest, Path::new("/state/journal.json"));
        assert!(told.len() <= 60, "{}", told.len());
        let all = told.join("\n");
        let named = |all_of: &[String]| {
            let named = all_of.iter().filter(|name| all.contains(name.as_str()));
            named.count()
        };
        let (named, runs_named) = (named(&at_login) + named(&rest), named(&at_login));
        let last = told.last().cloned().unwrap_or_default();
        let count = runs + others - named;
        let is_told = last.contains(&format!("There are {count} more files"))
            && last.ends_with("The whole list is in /state/journal.json.")
            && last.contains(" of them run by themselves") == (runs_named < runs);
        assert!(
            is_told == (count > 0),
            "{runs} and {others}: {count} {last}"
        );
        // Those that run by themselves come first.
        assert!(
            runs_named == runs || runs_named == named,
            "{runs} and {others}"
        );
    }
}
