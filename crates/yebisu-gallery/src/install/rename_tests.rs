use serde_json::json;

use super::*;

#[test]
fn a_script_gets_the_new_name_where_it_means_the_mod() {
    let script = r#"import x from "mods/notes/a.svg"; run("notes.open"); run('notes.') ;
run("mod.open", { name: "notes" }); keys("mod.open:notes"); ({ mod: 'notes' }); "my notes"; "notes""#;
    let expected = r#"import x from "mods/notes-bob/a.svg"; run("notes-bob.open"); run('notes.') ;
run("mod.open", { name: "notes-bob" }); keys("mod.open:notes-bob"); ({ mod: 'notes-bob' }); "my notes"; "notes""#;
    assert_eq!(rename_text(script, "notes", "notes-bob"), expected);
}

#[test]
fn a_layout_gets_the_new_names() {
    let layout = json!({"type": "row", "toast": "a", "link_handlers": ["a", "b"],
        "children": [{"content": {"mod": "a", "props": {"title": "a"}}}]});
    let renamed = rename_mods(&layout, &|name| match name {
        "a" => "a-2".to_owned(),
        other => other.to_owned(),
    });
    let expected = json!({"type": "row", "toast": "a-2", "link_handlers": ["a-2", "b"],
        "children": [{"content": {"mod": "a-2", "props": {"title": "a"}}}]});
    assert_eq!(renamed, expected);
}
