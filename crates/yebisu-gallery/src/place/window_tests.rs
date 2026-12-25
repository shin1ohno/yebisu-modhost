use serde_json::json;

use super::{super::layout::is_block_id, *};

fn main() -> Value {
    json!({"type": "row", "id": "root", "children": [
        {"type": "column", "id": "sidebar", "size": {"px": 240}, "children": [
            {"type": "block", "id": "sidebar-top", "content": {"mod": "sheet-side", "props": {"part": "top"}}},
            {"type": "column", "id": "sidebar-lists", "children": [
                {"type": "block", "id": "spaces", "content": {"mod": "sheet-side", "props": {"part": "spaces"}}},
                {"type": "block", "id": "agents", "content": {"mod": "sheet-side", "props": {"part": "agents"}}}]},
            {"type": "block", "id": "sidebar-foot", "content": {"mod": "sheet-side", "props": {"part": "foot"}}}]},
        {"type": "column", "id": "work", "children": [
            {"type": "block", "id": "tabs", "size": {"px": 40}, "content": {"mod": "sheet-tabs"}},
            {"type": "row", "id": "main", "children": [
                {"type": "block", "id": "terminal", "content": {"tab": true}},
                {"type": "stack", "id": "panel", "hidden": true, "size": {"px": 360}, "children": [
                    {"type": "block", "id": "files", "content": {"mod": "files"}},
                    {"type": "block", "id": "changes", "content": {"mod": "changes"}}]}]}]}]})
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
        let window = build(&main(), &[part("mine", spot)], "Try mine");
        let line = window.to_string();
        assert!(line.contains("\"mine\""), "{spot}: {line}");
        assert!(line.contains("\"tab\":true"), "{spot}: {line}");
        assert_eq!(text(&window, "title"), Some("Try mine"));
        check(&window);
    }
}

#[test]
fn a_replaced_piece_stands_where_the_shipped_one_was() {
    let window = build(&main(), &[part("mine", "tabs")], "Try mine");
    let line = window.to_string();
    assert!(!line.contains("sheet-tabs"), "{line}");
    let root = window.pointer("/children/1/children/0/content/mod");
    assert_eq!(root, Some(&json!("mine")), "{window:#}");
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
