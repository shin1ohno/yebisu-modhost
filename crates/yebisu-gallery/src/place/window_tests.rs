use serde_json::json;

use super::{super::layout::is_block_id, *};

/// Herdr's own window, as herdr-app 0.1.21 ships it.
fn main() -> Value {
    let text = include_str!("../../tests/data/main.json");
    serde_json::from_str(text).unwrap_or_default()
}

fn part(of: &str, at: Spot) -> Part {
    Part {
        of: of.to_owned(),
        ..Part::at(at)
    }
}

/// Every id once, and all fit for the app.
fn check(window: &Value) {
    let mut seen = BTreeSet::new();
    let mut open = vec![window];
    while let Some(node) = open.pop() {
        if let Some(id) = text(node, "id") {
            assert!(seen.insert(id), "{id} twice");
            assert!(is_block_id(id), "{id}");
        }
        open.extend(list(node, "children"));
    }
}

#[test]
fn every_spot_shows_its_mod_and_keeps_the_terminal() {
    let spots = [
        "tabs",
        "spaces",
        "agents",
        "lists",
        "sidebar",
        "side-top",
        "side-foot",
        "files",
        "changes",
        "header",
        "tabs-beside",
        "side-extra",
        "rail",
        "panel",
        "right",
        "left",
        "top-bar",
        "top",
        "bottom",
        "float",
        "toast",
        "menu",
        "link",
        "watch",
    ];
    for spot in spots {
        let window = build(&main(), &[part("mine", spot)], "Try mine", None);
        let line = window.to_string();
        assert!(line.contains("\"mine\""), "{spot}: {line}");
        assert!(line.contains("\"tab\":\"active\""), "{spot}: {line}");
        assert_eq!(text(&window, "title"), Some("Try mine"));
        check(&window);
    }
}

#[test]
fn a_replaced_piece_stands_where_the_shipped_one_was() {
    let window = build(&main(), &[part("mine", "tabs")], "Try mine", None);
    let bar = window.pointer("/children/1/children/0");
    let mine = bar.and_then(|bar| bar.pointer("/content/mod"));
    assert_eq!(mine, Some(&json!("mine")), "{window:#}");
    // As high as Herdr's own.
    assert_eq!(bar.and_then(node_px), Some(46.0));
}

#[test]
fn some_places_exclude_each_other() {
    let is_clash = |a, b| clash(&part("a", a), &part("b", b));
    assert!(is_clash("tabs", "tabs"));
    assert!(is_clash("sidebar", "agents"));
    assert!(is_clash("spaces", "lists"));
    assert!(is_clash("whole", "bottom"));
    assert!(is_clash("right", "left"));
    assert!(!is_clash("float", "float"));
    assert!(!is_clash("files", "changes"));
    assert!(!is_clash("whole", "toast"));
    assert!(!is_clash("tabs", "agents"));
}
