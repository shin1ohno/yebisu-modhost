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
    let sent = Plan::send(vec![opens(url, false)]);
    assert_eq!(plan_of(&["open", url])?, sent);
    assert_eq!(plan_of(&["open", "--", url])?, sent);
    assert_eq!(plan_of(&["open", "-a", "Safari", url])?, sent);
    assert_eq!(plan_of(&["open", "-gu", url])?, sent);
    assert_eq!(plan_of(&["xdg-open", url])?, sent);
    let mail = "mailto:a@example.com";
    assert_eq!(
        plan_of(&["open", url, mail])?,
        Plan::send(vec![opens(url, false), opens(mail, false)])
    );
    Ok(())
}

#[test]
fn files_go_by_their_absolute_path() -> Outcome {
    let here = std::env::current_dir()?;
    let manifest = here.join("Cargo.toml").to_string_lossy().into_owned();
    let folder = here.to_string_lossy().into_owned();
    let shown = |reveal| Plan::send(vec![opens(&manifest, reveal)]);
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
        Plan::send(vec![opens(&folder, false)])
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
        &[
            "wl-copy",
            "--type",
            "text/html",
            "--type",
            "x-special/gnome-copied-files",
        ],
        &["wl-copy", "--type=image/png", "words"],
        &["wl-copy", "--version"],
        &["wl-paste", "--type", "image/png"],
        &["wl-paste", "--watch", "cat"],
        &["pbcopy", "-pboard", "find"],
        &["xclip", "-t", "image/png", "a.png"],
        &["xclip", "-selection", "secondary"],
        &["xsel", "--secondary"],
        &["xclip", "-selection", "clipboard", "-t", "image/png", "-o"],
        &["xclip", "a.txt", "b.txt"],
        &["xclip", "-version"],
        &["notify-send", "--help"],
        &["notify-send"],
        &["terminal-notifier", "-list", "ALL"],
        &["terminal-notifier", "-remove", "ALL"],
        &["osascript", "-l", "JavaScript", "-e", "1"],
        &["osascript", "-e", "display dialog \"x\""],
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
    let input = |trim, primary| Plan::Read(Input::Copy { trim, primary });
    let given = |text: &str| {
        Plan::send(vec![Request::Copy {
            text: text.to_owned(),
            primary: false,
        }])
    };
    for line in [
        ["pbcopy"].as_slice(),
        &["pbcopy", "-pboard", "general"],
        &["wl-copy"],
        &["wl-copy", "--type", "text/plain"],
        &["xclip", "-selection", "clipboard"],
        &["xclip", "-sel", "c", "-i"],
        &["xsel", "--clipboard", "--input"],
        &["xsel", "-ib"],
        &["xsel", "-b"],
    ] {
        assert_eq!(plan_of(line)?, input(false, false), "{line:?}");
    }
    // The other selection of X11, which is the default there.
    for line in [
        ["wl-copy", "-p"].as_slice(),
        &["xclip"],
        &["xclip", "-sel", "primary"],
        &["xsel", "-i"],
    ] {
        assert_eq!(plan_of(line)?, input(false, true), "{line:?}");
    }
    assert_eq!(plan_of(&["wl-copy", "-n"])?, input(true, false));
    let line = ["xclip", "-r", "-sel", "clip"];
    assert_eq!(plan_of(&line)?, input(true, false));
    assert_eq!(plan_of(&["wl-copy", "two", "words"])?, given("two words"));
    assert_eq!(plan_of(&["wl-copy", "--", "-n"])?, given("-n"));
    assert_eq!(plan_of(&["wl-copy", "--clear"])?, given(""));
    assert_eq!(plan_of(&["xsel", "-bc"])?, given(""));
    Ok(())
}

#[test]
fn copying_pictures_and_files() -> Outcome {
    let mime = "image/png".to_owned();
    let picture = Input::Picture { mime };
    for line in [
        ["wl-copy", "--type", "image/png"].as_slice(),
        &["wl-copy", "--type=image/png"],
        &["xclip", "-selection", "clipboard", "-t", "image/png"],
    ] {
        assert_eq!(plan_of(line)?, Plan::Read(picture.clone()), "{line:?}");
    }
    let line = ["xclip", "-sel", "c", "-t", "image/png", "-i", "a.png"];
    assert_eq!(plan_of(&line)?, Plan::File("a.png".into(), picture));
    let copy = Input::Copy {
        trim: false,
        primary: false,
    };
    let line = ["xclip", "-sel", "clip", "a.txt"];
    assert_eq!(plan_of(&line)?, Plan::File("a.txt".into(), copy));
    Ok(())
}

#[test]
fn pasting() -> Outcome {
    let paste = |primary, ends_line| Plan::Paste { primary, ends_line };
    for line in [
        ["pbpaste"].as_slice(),
        &["pbpaste", "-Prefer", "txt"],
        &["wl-paste", "-n"],
        &["wl-paste", "--no-newline", "-t", "text/plain"],
        &["xclip", "-selection", "clipboard", "-o"],
        &["xclip", "-o", "-sel", "c", "-t", "UTF8_STRING"],
        &["xsel", "--clipboard", "--output"],
        &["xsel", "-bo"],
    ] {
        assert_eq!(plan_of(line)?, paste(false, false), "{line:?}");
    }
    assert_eq!(plan_of(&["wl-paste"])?, paste(false, true));
    assert_eq!(plan_of(&["xclip", "-o"])?, paste(true, false));
    // Without anything on standard input it writes.
    assert_eq!(plan_with(&["xsel", "-b"], false)?, paste(false, false));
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
        Plan::send(vec![Request::Notify {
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
fn notifications_with_a_number_or_an_end() -> Outcome {
    let Plan::Send { requests, print } = plan_of(&["notify-send", "-p", "Done"])? else {
        return Err("not sent".into());
    };
    let [Request::Notify { tag, .. }] = requests.as_slice() else {
        return Err("no notification".into());
    };
    assert_eq!(print, format!("{tag}\n"));
    assert!(tag.parse::<u32>().is_ok());
    let end = |tag: &str| {
        let tag = tag.to_owned();
        Plan::send(vec![Request::NotifyEnd { tag }])
    };
    let line = ["terminal-notifier", "-remove", "tests"];
    assert_eq!(plan_of(&line)?, end("tests"));
    let line = ["terminal-notifier", "-title", "only a title"];
    let message = Input::Message {
        title: "only a title".to_owned(),
        tag: String::new(),
    };
    assert_eq!(plan_of(&line)?, Plan::Read(message));
    assert_eq!(plan_with(&line, false)?, Plan::Real);
    Ok(())
}

#[test]
fn scripts() -> Outcome {
    let expected = Plan::send(vec![Request::Notify {
        title: "b".to_owned(),
        body: "a".to_owned(),
        tag: String::new(),
    }]);
    let line = [
        "osascript",
        "-e",
        "on run argv",
        "-e",
        "display notification (item 1 of argv) with title (item 2 of argv)",
        "-e",
        "end run",
        "--",
        "a",
        "b",
    ];
    assert_eq!(plan_of(&line)?, expected);
    let script = || Input::Script(vec!["a".to_owned()]);
    let line = ["osascript", "script.applescript", "a"];
    assert_eq!(
        plan_of(&line)?,
        Plan::File("script.applescript".into(), script())
    );
    assert_eq!(plan_of(&["osascript", "-", "a"])?, Plan::Read(script()));
    Ok(())
}

#[test]
fn sounds() -> Outcome {
    let folder = std::env::temp_dir().join(format!("yebisu-shim-sounds-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = |name: &str| {
        let path = folder.join(name);
        let written = std::fs::write(&path, [1; 16_000]);
        written.map(|()| path.to_string_lossy().into_owned())
    };
    let done = file("herdr-app-4711-done.mp3")?;
    let other = file("ding.wav")?;
    let sound = |name: &str, seconds| {
        let name = name.to_owned();
        Plan::send(vec![Request::Sound { name, seconds }])
    };
    assert_eq!(plan_of(&["paplay", &done])?, sound("done", 1.0));
    let line = ["afplay", "-v", "0.5", &other];
    assert_eq!(plan_of(&line)?, sound(&other, 1.0));
    let line = ["afplay", &other, "-t", "0.25"];
    assert_eq!(plan_of(&line)?, sound(&other, 0.25));
    assert_eq!(plan_of(&["aplay", "-q", &other])?, sound(&other, 1.0));
    let line = ["paplay", "--volume=3000", &other];
    assert_eq!(plan_of(&line)?, sound(&other, 1.0));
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
