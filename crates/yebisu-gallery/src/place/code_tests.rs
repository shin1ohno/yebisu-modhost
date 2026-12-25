use std::{error::Error, fs};

use super::*;

#[test]
fn a_copy_of_a_shipped_mod_is_seen() -> Result<(), Box<dyn Error>> {
    let mods = tempfile::tempdir()?;
    let line = |of: &str, at: usize| format!("const {of}{at} = something({at}, \"{of} words\");");
    let code = |of: &str, count| -> String {
        let lines: Vec<String> = (0..count).map(|at| line(of, at)).collect();
        lines.join("\n")
    };
    for name in ["spaces", "agents"] {
        fs::create_dir(mods.path().join(name))?;
        fs::write(mods.path().join(name).join("main.js"), code(name, 20))?;
    }
    let prints = Prints::read(mods.path());
    let half = format!(
        "{}\nconst mine = \"nothing like it at all\";",
        code("spaces", 10)
    );
    let copy = prints.copy_of(&half).ok_or("no copy")?;
    assert_eq!(copy.of, "spaces");
    assert!((copy.share - 0.5).abs() < 1e-9, "{}", copy.share);
    assert_eq!(prints.copy_of(&code("spaces", 5)), None);
    assert_eq!(prints.copy_of(&code("other", 40)), None);
    Ok(())
}

#[test]
fn code_shows_what_a_mod_is() {
    let toast = "const { title, body, level } = props(); run(closeOverlay)";
    assert_eq!(by_code(toast), Some("toast"));
    assert_eq!(by_code("const id = props().pane"), Some("header"));
    assert_eq!(by_code("const p = placement();"), Some("float"));
    let tabs = r#"run("tab.select"); run("tab.close"); run("tab.new"); run("tab.move")"#;
    assert_eq!(by_code(tabs), Some("tabs"));
    let spaces = r#"for (const s of spaces()) run("space.select"); run("space.new")"#;
    assert_eq!(by_code(spaces), Some("spaces"));
    assert_eq!(by_code("render() { return div() }"), None);
    assert!(confirms("run(closeOverlay)", "toast"));
    assert!(!confirms("", "toast"));
    assert!(!confirms("anything", "bottom"));
}

#[test]
fn an_empty_view_and_a_wanted_id() {
    assert_eq!(has_empty_view("render() { return null; }"), Some(true));
    assert_eq!(has_empty_view(&".child(x)".repeat(7)), Some(false));
    assert_eq!(has_empty_view("render() { return div().child(x) }"), None);
    let script = r#"run("layout.toggle", { id: "files" }); run("layout.show", { id: "inbox" })"#;
    assert_eq!(layout_id(script, &["files"]).as_deref(), Some("inbox"));
    assert!(opens_itself("openOverlay({ mod: \"mine\" })", "mine"));
    assert!(!opens_itself("openOverlay({ mod: \"other\" })", "mine"));
}
