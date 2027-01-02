use super::*;

fn entry(key: &str, commit: &str, pushed: &str) -> Listed {
    Listed {
        key: key.to_owned(),
        kind: Kind::Mod,
        repository: "me/tools".to_owned(),
        commit: commit.to_owned(),
        path: String::new(),
        name: key.to_owned(),
        blurb: String::new(),
        stars: 0,
        pushed: pushed.to_owned(),
        layout_files: Vec::new(),
        mod_names: Vec::new(),
        picture: None,
    }
}

fn trial(commit: &str, outcome: Outcome, at: u64) -> Trial {
    Trial {
        commit: commit.to_owned(),
        outcome,
        at,
        ..Trial::default()
    }
}

#[test]
fn only_what_is_new_is_tried_and_the_youngest_first() {
    let listing = Listing {
        entries: vec![
            entry("old", "1", "2026-01-01"),
            entry("changed", "2", "2026-02-01"),
            entry("new", "1", "2026-03-01"),
            entry("lost", "1", "2026-01-02"),
            entry("lost-now", "1", "2026-01-03"),
        ],
        ..Listing::default()
    };
    let now = 10 * AGAIN;
    let tries = Tries::from([
        ("old".to_owned(), trial("1", Outcome::Fails, 1)),
        ("changed".to_owned(), trial("1", Outcome::Works, now)),
        ("lost".to_owned(), trial("1", Outcome::Unread, 1)),
        ("lost-now".to_owned(), trial("1", Outcome::Unread, now - 5)),
    ]);
    let keys: Vec<&str> = new_ones(&listing, &tries, now)
        .into_iter()
        .map(|entry| entry.key.as_str())
        .collect();
    assert_eq!(keys, ["new", "changed", "lost"]);
}

#[test]
fn a_trial_is_a_sentence_and_a_record() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut trial = trial("1", Outcome::Read, 1);
    trial.text = "As a dialog: clock.".to_owned();
    assert_eq!(trial.to_string(), "Not run yet. As a dialog: clock.");
    let line = serde_json::to_string(&trial)?;
    assert!(line.contains("\"outcome\":\"read\""), "{line}");
    assert_eq!(serde_json::from_str::<Trial>(&line)?, trial);
    Ok(())
}
