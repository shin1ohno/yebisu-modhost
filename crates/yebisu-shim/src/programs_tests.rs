//! Command lines as mods of the gallery write them.

use std::{ffi::OsString, os::unix::ffi::OsStringExt};

use super::*;

type Outcome = std::result::Result<(), Box<dyn std::error::Error>>;

fn plan_of(line: &[&str]) -> Result<Plan> {
    plan_with(line, true)
}

fn plan_with(line: &[&str], has_input: bool) -> Result<Plan> {
    let [name, arguments @ ..] = line else {
        return Ok(Plan::Real);
    };
    let arguments: Vec<OsString> = arguments.iter().map(OsString::from).collect();
    plan(name, &arguments, has_input)
}

fn opens(target: &str, reveal: bool) -> Request {
    Request::Open {
        target: target.to_owned(),
        reveal,
    }
}

#[test]
fn urls_go_as_they_are() -> Outcome {
    let url = "https://example.com/a?b=c%20d#e";
    let sent = Plan::Send(vec![opens(url, false)]);
    assert_eq!(plan_of(&["open", url])?, sent);
    assert_eq!(plan_of(&["open", "--", url])?, sent);
    assert_eq!(plan_of(&["open", "-a", "Safari", url])?, sent);
    assert_eq!(plan_of(&["open", "-gu", url]).ok(), Some(Plan::Real));
    assert_eq!(plan_of(&["xdg-open", url])?, sent);
    let mail = "mailto:a@example.com";
    assert_eq!(
        plan_of(&["open", url, mail])?,
        Plan::Send(vec![opens(url, false), opens(mail, false)])
    );
    Ok(())
}

#[test]
fn files_go_by_their_absolute_path() -> Outcome {
    let here = std::env::current_dir()?;
    let manifest = here.join("Cargo.toml").to_string_lossy().into_owned();
    let folder = here.to_string_lossy().into_owned();
    let shown = |reveal| Plan::Send(vec![opens(&manifest, reveal)]);
    assert_eq!(plan_of(&["open", "Cargo.toml"])?, shown(false));
    assert_eq!(plan_of(&["open", "-R", "--", "Cargo.toml"])?, shown(true));
    assert_eq!(
        plan_of(&["open", "-a", "Visual Studio Code", "Cargo.toml"])?,
        shown(false)
    );
    assert_eq!(plan_of(&["xdg-open", "Cargo.toml"])?, shown(false));
    let encoded = format!("file://{}", manifest.replace("Cargo", "%43argo"));
    assert_eq!(plan_of(&["xdg-open", &encoded])?, shown(false));
    assert_eq!(
        plan_of(&["open", "."])?,
        Plan::Send(vec![opens(&folder, false)])
    );
    // As the real ones fail.
    for (name, code) in [("open", 1), ("xdg-open", 2)] {
        let failed = plan_of(&[name, "no such file"]);
        assert!(matches!(failed, Err(Error::NoFile { exit_code, .. }) if exit_code == code));
    }
    Ok(())
}

#[test]
fn what_only_the_host_can_do_stays_there() -> Outcome {
    for line in [
        ["open", "-a", "Docker"].as_slice(),
        &["open", "-Ra", "Zed"],
        &["open", "-R", "-a", "Zed"],
        &["open"],
        &["open", "-f"],
        &["xdg-open", "--version"],
        &["xdg-open"],
        &["wl-copy", "--type", "image/png"],
        &["wl-copy", "--type=image/png"],
        &["wl-copy", "--version"],
        &["wl-paste", "--type", "image/png"],
        &["wl-paste", "--watch", "cat"],
        &[
            "xclip",
            "-selection",
            "clipboard",
            "-t",
            "image/png",
            "-i",
            "a.png",
        ],
        &["xclip", "-selection", "clipboard", "-t", "image/png", "-o"],
        &["xclip", "a.txt"],
        &["xclip", "-version"],
        &["notify-send", "--help"],
        &["notify-send"],
        &["terminal-notifier", "-list", "ALL"],
        &["terminal-notifier", "-title", "only a title"],
        &["afplay"],
        &["aplay", "-L"],
        &["afplay", "no such file.mp3"],
        &["something else"],
    ] {
        assert_eq!(plan_of(line)?, Plan::Real, "{line:?}");
    }
    let not_text = OsString::from_vec(vec![0xff]);
    assert_eq!(plan("open", &[not_text], true)?, Plan::Real);
    Ok(())
}

#[test]
fn copying() -> Outcome {
    let input = |trim| Plan::Copy(Text::Input { trim });
    let given = |text: &str| Plan::Copy(Text::Given(text.to_owned()));
    for line in [
        ["pbcopy"].as_slice(),
        &["wl-copy"],
        &["wl-copy", "--type", "text/plain"],
        &["xclip"],
        &["xclip", "-selection", "clipboard"],
        &["xclip", "-sel", "c", "-i"],
        &["xsel", "--clipboard", "--input"],
        &["xsel", "-ib"],
        &["xsel", "-b"],
    ] {
        assert_eq!(plan_of(line)?, input(false), "{line:?}");
    }
    assert_eq!(plan_of(&["wl-copy", "-n"])?, input(true));
    assert_eq!(plan_of(&["xclip", "-r", "-sel", "clip"])?, input(true));
    assert_eq!(plan_of(&["wl-copy", "two", "words"])?, given("two words"));
    assert_eq!(plan_of(&["wl-copy", "--", "-n"])?, given("-n"));
    assert_eq!(plan_of(&["wl-copy", "--clear"])?, given(""));
    assert_eq!(plan_of(&["xsel", "-bc"])?, given(""));
    Ok(())
}

#[test]
fn pasting() -> Outcome {
    for line in [
        ["pbpaste"].as_slice(),
        &["wl-paste", "-n"],
        &["wl-paste", "--no-newline", "-t", "text/plain"],
        &["xclip", "-selection", "clipboard", "-o"],
        &["xclip", "-o", "-sel", "c", "-t", "UTF8_STRING"],
        &["xsel", "--clipboard", "--output"],
        &["xsel", "-bo"],
    ] {
        assert_eq!(plan_of(line)?, Plan::Paste(Output::Text), "{line:?}");
    }
    assert_eq!(plan_of(&["wl-paste"])?, Plan::Paste(Output::Line));
    // Without anything on standard input it writes.
    assert_eq!(
        plan_with(&["xsel", "-b"], false)?,
        Plan::Paste(Output::Text)
    );
    for line in [
        ["wl-paste", "--list-types"].as_slice(),
        &["xclip", "-selection", "clipboard", "-t", "TARGETS", "-o"],
        &["xclip", "-o", "-t", "TARGETS"],
    ] {
        assert!(matches!(plan_of(line)?, Plan::Print(types) if !types.contains("image")));
    }
    Ok(())
}

#[test]
fn notifications() -> Outcome {
    let notify = |title: &str, body: &str, tag: &str| {
        Plan::Send(vec![Request::Notify {
            title: title.to_owned(),
            body: body.to_owned(),
            tag: tag.to_owned(),
        }])
    };
    let line = [
        "notify-send",
        "-a",
        "Herdr",
        "-i",
        "herdr-app",
        "-A",
        "default=Open",
        "--",
        "Build",
        "-ok",
    ];
    assert_eq!(plan_of(&line)?, notify("Build", "-ok", ""));
    let line = [
        "notify-send",
        "--app-name=Herdr",
        "--urgency=critical",
        "-ucritical",
        "--replace-id=7",
        "Done",
    ];
    assert_eq!(plan_of(&line)?, notify("Done", "", "7"));
    let line = [
        "terminal-notifier",
        "-title",
        "Herdr",
        "-subtitle",
        "api",
        "-message",
        "Tests pass",
        "-group",
        "tests",
        "-sound",
        "default",
    ];
    assert_eq!(plan_of(&line)?, notify("Herdr", "api\nTests pass", "tests"));
    Ok(())
}

#[test]
fn sounds() -> Outcome {
    let folder = std::env::temp_dir().join(format!("yebisu-shim-sounds-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = |name: &str| {
        let path = folder.join(name);
        std::fs::write(&path, "x").map(|()| path.to_string_lossy().into_owned())
    };
    let done = file("herdr-app-4711-done.mp3")?;
    let other = file("ding.wav")?;
    let sound = |name: &str| {
        Plan::Send(vec![Request::Sound {
            name: name.to_owned(),
        }])
    };
    assert_eq!(plan_of(&["paplay", &done])?, sound("done"));
    assert_eq!(plan_of(&["afplay", "-v", "0.5", &other])?, sound(&other));
    assert_eq!(plan_of(&["aplay", "-q", &other])?, sound(&other));
    std::fs::remove_dir_all(folder)?;
    Ok(())
}

#[test]
fn the_build_installs_every_name() {
    let script = include_str!("../../../host/build.py");
    for name in NAMES {
        assert!(script.contains(&format!("\"{name}\"")), "{name}");
    }
}
