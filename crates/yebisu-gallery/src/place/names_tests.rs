use serde_json::json;

use super::*;

#[test]
fn ids_and_names_stand_for_pieces() {
    assert_eq!(by_id("My_Tab Bar"), Some("tabs"));
    assert_eq!(by_id("sidebar-lists"), Some("lists"));
    assert_eq!(by_id("tabs-of-mine"), None);
    assert_eq!(by_name("agentTabs", None), Some("tabs"));
    assert_eq!(by_name("tabs-pro", None), Some("tabs"));
    assert_eq!(by_name("my-pane", None), Some("header"));
    assert_eq!(by_name("cozy", Some(" Status Bar ")), Some("status"));
    assert_eq!(by_name("cozy", None), None);
}

#[test]
fn nodes_with_shipped_mods_are_pieces() {
    let node = |content| json!({"type": "block", "content": content});
    let side = |part| node(json!({"mod": "sheet-side", "props": {"part": part}}));
    assert_eq!(shipped_piece(&side("foot")), Some("side-foot"));
    assert_eq!(shipped_piece(&side("else")), Some("spaces"));
    let chrome = node(json!({"mod": "workspace-chrome", "props": {"footer": true}}));
    assert_eq!(shipped_piece(&chrome), Some("side-foot"));
    let foreign = json!({"type": "block", "id": "status", "content": {"mod": "x"}});
    assert_eq!(shipped_piece(&foreign), Some("status"));
}
