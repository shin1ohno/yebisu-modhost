use serde_json::json;

use super::*;

#[test]
fn json_is_read_out_of_documents() {
    let docs = "Add {\"mod\": \"a\"} here:\n```json\n// a block\n{\"mod\": \"b\", \"size\": [1, 2,],}\n```\n";
    let found: Vec<Value> = json_in(docs).into_iter().map(|(_, value)| value).collect();
    assert_eq!(
        found,
        [json!({"mod": "b", "size": [1, 2]}), json!({"mod": "a"})]
    );
}

#[test]
fn lines_of_a_paragraph_are_one() {
    let docs = "one\ntwo\n\n- three\nfour\n```\na\nb\n```";
    assert_eq!(flow(docs), "one two\n\n- three four\n```\na\nb\n```");
}

#[test]
fn a_sentence_says_what_a_mod_replaces() {
    assert_eq!(
        says_replaces("Use `my-bar` instead of `sheet-tabs`.", "my-bar"),
        Some("tabs")
    );
    assert_eq!(
        says_replaces("把 `spaces` 替换为 `my-list`。", "my-list"),
        Some("spaces")
    );
    assert_eq!(
        says_replaces("`my-bar` stands beside `sheet-tabs`.", "my-bar"),
        None
    );
    let menu = "Set the root field `terminal_menu` to \"asks\" to use it.";
    assert_eq!(root_field(menu, "asks"), Some("menu"));
    assert_eq!(root_field(menu, "ask"), None);
}

#[test]
fn a_pane_is_opened_as_the_documents_say() -> Result<(), &'static str> {
    let docs = "Run `herdr-app do pane.split --mod notes --direction down`.";
    let pane = as_pane(docs, "notes").ok_or("no pane")?;
    assert_eq!(pane.command, "pane.split");
    assert!(pane.is_down());
    let docs = "`herdr-app do tab.new --mod notes --name \"My notes\"`";
    let pane = as_pane(docs, "notes").ok_or("no tab")?;
    assert_eq!(
        Value::from(pane.args),
        json!({"mod": "notes", "name": "My notes"})
    );
    assert_eq!(as_pane(docs, "note"), None);
    Ok(())
}

#[test]
fn a_snippet_places_a_mod() {
    let docs = "Add this block to the sidebar, below agents:\n```json\n{\"type\": \"block\", \"id\": \"usage\", \"size\": {\"px\": 64}, \"content\": {\"mod\": \"usage\"}}\n```\n";
    let names = BTreeSet::from(["usage".to_owned()]);
    let none = BTreeMap::from([("usage".to_owned(), None)]);
    let sizes = BTreeMap::from([("usage".to_owned(), None)]);
    let found = from_docs(docs, &names, &none, &sizes);
    let part = found.get("usage").and_then(|parts| parts.first());
    assert_eq!(part.map(|part| part.at), Some("side-extra"));
    assert_eq!(part.and_then(|part| part.px), Some(64.0));
}
