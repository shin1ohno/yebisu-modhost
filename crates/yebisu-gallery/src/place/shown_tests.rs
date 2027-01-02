use serde_json::json;

use super::*;

fn at(layout: &Value, name: &str) -> Vec<Spot> {
    let parts = tree_parts(layout, name, None);
    parts.iter().map(|part| part.at).collect()
}

fn window() -> Value {
    json!({"type": "row", "toast": "ding", "terminal_menu": "ask", "link_handlers": ["pr"], "children": [
        {"type": "column", "id": "sidebar", "size": {"px": 240}, "children": [
            {"type": "block", "id": "spaces", "content": {"mod": "spaces"}},
            {"type": "block", "id": "usage", "size": {"px": 60}, "content": {"mod": "usage"}},
            {"type": "block", "id": "agents", "content": {"mod": "agents"}},
            {"type": "block", "id": "me", "size": {"px": 40}, "content": {"mod": "account"}}]},
        {"type": "column", "id": "work", "children": [
            {"type": "block", "id": "terminal",
             "content": {"tab": true, "pane": {"header": {"content": {"mod": "head"}}}},
             "floating": [{"content": {"mod": "pet"}, "position": "bottom-right"}]},
            {"type": "block", "id": "foot", "size": {"px": 24}, "content": {"mod": "line"}}]},
        {"type": "block", "id": "side", "size": {"px": 320}, "content": {"mod": "panel"}}]})
}

#[test]
fn a_layout_tells_where_each_mod_stands() {
    let window = window();
    assert_eq!(at(&window, "ding"), ["toast"]);
    assert_eq!(at(&window, "ask"), ["menu"]);
    assert_eq!(at(&window, "pr"), ["link"]);
    assert_eq!(at(&window, "head"), ["header"]);
    assert_eq!(at(&window, "pet"), ["float"]);
    assert_eq!(at(&window, "usage"), ["side-extra"]);
    assert_eq!(at(&window, "account"), ["side-foot"]);
    assert_eq!(at(&window, "line"), ["bottom"]);
    assert_eq!(at(&window, "panel"), ["right"]);
    assert_eq!(at(&window, "nobody"), Vec::<Spot>::new());
}

#[test]
fn its_size_comes_with_it() {
    let parts = tree_parts(&window(), "panel", None);
    assert_eq!(parts.first().and_then(|part| part.px), Some(320.0));
}
