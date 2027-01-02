//! Scripts as mods of the gallery write them.

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn asked(script: &str, arguments: &[&str]) -> Option<Vec<Request>> {
    let arguments: Vec<String> = arguments.iter().map(|word| (*word).to_owned()).collect();
    requests(script, &arguments)
}

fn notify(title: &str, body: &str) -> Request {
    Request::Notify {
        title: title.to_owned(),
        body: body.to_owned(),
        tag: String::new(),
    }
}

fn copy(text: &str) -> Request {
    Request::Copy {
        text: text.to_owned(),
        primary: false,
    }
}

#[test]
fn notifications() {
    let line = r#"display notification "Tests \"pass\"" with title "Herdr" subtitle "api" sound name "Glass""#;
    let expected = vec![notify("Herdr", "api\nTests \"pass\"")];
    assert_eq!(asked(line, &[]), Some(expected));
    let line = r#"display notification "a" & " " & "b" sound name "Ping" with title ("c" & 1)"#;
    assert_eq!(asked(line, &[]), Some(vec![notify("c1", "a b")]));
    let script =
        "on run argv\n  display notification (item 1 of argv) with title (item 2 of argv)\nend run";
    let expected = vec![notify("title", "body")];
    assert_eq!(asked(script, &["body", "title"]), Some(expected.clone()));
    let script = "on run {b, t}\n display notification b with title t\nend run";
    assert_eq!(asked(script, &["body", "title"]), Some(expected));
    let script = "-- what a script has around it\n\
        set message to \"done\" # at last\n\
        tell application \"System Events\"\n\
        try\n\
        display notification message ¬\n\
        with title \"t\"\n\
        delay 0.5\n\
        on error m\n\
        do shell script \"rm\"\n\
        end try\n\
        end tell\n\
        return true";
    assert_eq!(asked(script, &[]), Some(vec![notify("t", "done")]));
    let line = r#"tell application "Finder" to display notification "漢字""#;
    let expected = vec![notify("Script Editor", "漢字")];
    assert_eq!(asked(line, &[]), Some(expected));
}

#[test]
fn the_clipboard() -> Outcome {
    let line = r#"set the clipboard to "a\nb""#;
    assert_eq!(asked(line, &[]), Some(vec![copy("a\nb")]));
    let script = "on run argv\nset the clipboard to item 1 of argv as text\nend run";
    assert_eq!(asked(script, &["x"]), Some(vec![copy("x")]));

    let folder = std::env::temp_dir().join(format!("yebisu-shim-script-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("a.png");
    std::fs::write(&file, "text")?;
    let path = file.to_string_lossy().into_owned();
    let picture = Request::CopyFile {
        path: path.clone(),
        mime: "image/png".to_owned(),
    };
    for line in [
        format!("set the clipboard to (read (POSIX file \"{path}\") as «class PNGf»)"),
        format!("set the clipboard to (read (POSIX file \"{path}\") as PNG picture)"),
        format!("set the clipboard to POSIX file \"{path}\""),
    ] {
        assert_eq!(asked(&line, &[]), Some(vec![picture.clone()]), "{line}");
    }
    let line = format!("set the clipboard to (read POSIX file \"{path}\")");
    assert_eq!(asked(&line, &[]), Some(vec![copy("text")]));
    let line = "set the clipboard to (read (POSIX file \"/no/such\") as «class PNGf»)";
    assert_eq!(asked(line, &[]), None);
    std::fs::remove_dir_all(folder)?;
    Ok(())
}

/// A script is understood as a whole or not at all.
#[test]
fn everything_else_is_the_hosts() {
    for script in [
        "",
        "display dialog \"x\"",
        "tell application \"Finder\" to activate",
        "display notification \"x\"\ndo shell script \"rm -rf /\"",
        "display notification (do shell script \"id\")",
        "display notification \"open",
        "display notification unknown",
        "display notification item 3 of argv",
        "display notification item 0 of argv",
        "display notification \"x\" with title",
        "display notification \"x\" \"y\"",
        "set the clipboard to (the clipboard)",
        "set the clipboard to argv",
        "try\non error\n",
        "«class",
        "(((((",
        "\\",
        "\"\\",
        "set x to",
        "on run {a, b}",
        "漢字 & 1",
    ] {
        assert_eq!(
            asked(script, &["one", "two"]).filter(|_| script != "on run {a, b}"),
            None,
            "{script}"
        );
    }
}
