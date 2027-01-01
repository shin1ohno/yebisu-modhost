use serde_json::json;

use super::*;

fn renames(names: &[(&str, &str)]) -> Renames {
    let names: Vec<(String, String)> = names
        .iter()
        .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
        .collect();
    Renames::new(names.iter().map(|(from, to)| (from, to)))
}

#[test]
fn a_script_gets_the_new_name_where_it_means_the_mod() {
    let script = r#"import x from "mods/notes/a.svg"; run("notes.open"); run('notes.') ;
run("mod.open", { name: "notes" }); keys("mod.open:notes"); ({ mod: 'notes' }); "my notes"; "notes""#;
    let expected = r#"import x from "mods/notes-bob/a.svg"; run("notes-bob.open"); run('notes.') ;
run("mod.open", { name: "notes-bob" }); keys("mod.open:notes-bob"); ({ mod: 'notes-bob' }); "my notes"; "notes""#;
    let renames = renames(&[("notes", "notes-bob"), ("other", "notes")]);
    assert_eq!(renames.text(script).as_deref(), Some(expected));
    assert_eq!(renames.text("\"notes\" mods/notesx/"), None);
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

/// One text for all names: a new name that is another mod's old one stays.
#[test]
fn names_are_written_once() {
    let renames = renames(&[("a", "b"), ("b", "c"), ("My Mod", "my-mod")]);
    let text = r#"'mods/a/x' "b.run" {"mod": "a"} 'mods/My Mod' "My Mod.open" "b""#;
    let expected = r#"'mods/b/x' "c.run" {"mod": "b"} 'mods/my-mod' "my-mod.open" "b""#;
    assert_eq!(renames.text(text).as_deref(), Some(expected));
    let action = r#"{"command": "a.Run it", "args": {"name": "x a.y"}}"#;
    let expected = r#"{"command": "b.Run it", "args": {"name": "x a.y"}}"#;
    assert_eq!(renames.action(action).as_deref(), Some(expected));
    assert_eq!(renames.text(action), None);
}

#[test]
fn only_mods_that_a_text_means_are_mentioned() {
    let names = ["a", "b", "c"].map(str::to_owned).into();
    let found = Renames::mentioned(&names, "'a.open' \"b\" 'mods/c/'");
    assert_eq!(found, ["a", "c"].map(str::to_owned).into());
}
