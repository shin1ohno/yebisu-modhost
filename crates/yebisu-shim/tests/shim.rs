//! The installed links, a window that answers, and a real program behind them.

use std::{
    error::Error,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{PermissionsExt, symlink},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::mpsc::{Receiver, channel},
    thread,
};

use serde_json::{Value, json};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A folder of links, a folder with a real `pbcopy` and `xdg-open`, a socket.
struct Host {
    folder: PathBuf,
}

impl Host {
    fn new(name: &str) -> Outcome<Self> {
        let id = std::process::id();
        let folder = std::env::temp_dir().join(format!("yebisu-shim-{name}-{id}"));
        let _ = std::fs::remove_dir_all(&folder);
        for part in ["shims", "real"] {
            std::fs::create_dir_all(folder.join(part))?;
        }
        for name in [
            "osascript",
            "pbcopy",
            "pbpaste",
            "wl-copy",
            "wl-paste",
            "xdg-open",
        ] {
            symlink(
                env!("CARGO_BIN_EXE_yebisu-shim"),
                folder.join("shims").join(name),
            )?;
        }
        for name in ["pbcopy", "xdg-open"] {
            let path = folder.join("real").join(name);
            std::fs::write(&path, "#!/bin/sh\necho \"real $0 $*\"; /bin/cat; exit 7\n")?;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(Self { folder })
    }

    fn socket(&self) -> PathBuf {
        self.folder.join("socket")
    }

    /// Answers every connection with `answer` and reports what it was asked.
    fn window(&self, answer: Value) -> Outcome<Receiver<Value>> {
        let listener = UnixListener::bind(self.socket())?;
        let (asked, questions) = channel();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                if BufReader::new(&stream).read_line(&mut line).is_err() {
                    return;
                }
                let _ = asked.send(serde_json::from_str(&line).unwrap_or(Value::Null));
                let _ = writeln!(&stream, "{answer}");
            }
        });
        Ok(questions)
    }

    fn run(&self, name: &str, arguments: &[&str], input: &str) -> Outcome<Output> {
        let folder = |part: &str| self.folder.join(part).display().to_string();
        // Nothing of the system's: macOS has a `pbpaste` of its own.
        let path = format!("{}:{}", folder("shims"), folder("real"));
        let mut child = Command::new(self.folder.join("shims").join(name))
            .args(arguments)
            .env_clear()
            .env("PATH", path)
            .env("YEBISU_REMOTE", self.socket())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes());
        }
        Ok(child.wait_with_output()?)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_request_reaches_the_window() -> Outcome {
    let host = Host::new("asks")?;
    let questions = host.window(json!({"ok": true}))?;
    let output = host.run("xdg-open", &["https://example.com/"], "")?;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let expected = json!({
        "t": "request", "what": "open", "target": "https://example.com/", "reveal": false,
    });
    assert_eq!(questions.recv()?, expected);
    let output = host.run("pbcopy", &[], "漢字\n")?;
    assert!(output.status.success() && output.stdout.is_empty());
    let expected = json!({
        "t": "request", "what": "copy", "text": "漢字\n", "primary": false,
    });
    assert_eq!(questions.recv()?, expected);
    Ok(())
}

#[test]
fn pictures_and_scripts_come_on_standard_input() -> Outcome {
    let host = Host::new("input")?;
    let questions = host.window(json!({"ok": true}))?;
    let picture = "\u{89}PNG, or so it says";
    for size in [1, 2] {
        let output = host.run("wl-copy", &["-t", "image/png"], &picture.repeat(size))?;
        assert!(output.status.success(), "{}", text(&output.stderr));
        let asked = questions.recv()?;
        assert_eq!(
            (&asked["what"], &asked["mime"]),
            (&json!("copy_file"), &json!("image/png"))
        );
        let path = asked["path"].as_str().ok_or("no path")?;
        assert_eq!(std::fs::read_to_string(path)?, picture.repeat(size));
        assert_eq!(std::fs::metadata(path)?.permissions().mode() & 0o777, 0o600);
    }
    // One picture and nothing half written.
    let kept = std::fs::read_dir(&host.folder)?.filter_map(Result::ok);
    let kept = kept.filter(|entry| entry.file_name().to_string_lossy().contains("picture"));
    assert_eq!(kept.count(), 1);
    let output = host.run(
        "osascript",
        &[],
        "display notification \"a\" with title \"b\"",
    )?;
    assert!(output.status.success(), "{}", text(&output.stderr));
    let expected = json!({"t": "request", "what": "notify", "title": "b", "body": "a", "tag": ""});
    assert_eq!(questions.recv()?, expected);
    Ok(())
}

/// Two installations on one `PATH` do not call each other for ever.
#[test]
fn shims_do_not_run_in_circles() -> Outcome {
    let host = Host::new("circle")?;
    let copy = host.folder.join("real").join("pbpaste");
    std::fs::copy(env!("CARGO_BIN_EXE_yebisu-shim"), copy)?;
    let output = host.run("pbpaste", &[], "")?;
    assert_eq!(output.status.code(), Some(127));
    Ok(())
}

#[test]
fn the_clipboard_comes_back_or_not() -> Outcome {
    let host = Host::new("pastes")?;
    let _questions = host.window(json!({"ok": true, "text": "a\nb"}))?;
    assert_eq!(text(&host.run("pbpaste", &[], "")?.stdout), "a\nb");
    assert_eq!(text(&host.run("wl-paste", &[], "")?.stdout), "a\nb\n");
    let types = host.run("wl-paste", &["-l"], "")?;
    assert!(text(&types.stdout).contains("text/plain"));

    let host = Host::new("refused")?;
    let _questions = host.window(json!({"ok": true}))?;
    let output = host.run("pbpaste", &[], "")?;
    assert!(output.stdout.is_empty());
    assert_eq!(output.status.code(), Some(1));
    Ok(())
}

/// The real program gets the arguments and what was read from standard input,
/// and its exit code is passed on.
fn runs_the_real_one(host: &Host) -> Outcome {
    let real = |name: &str| Path::new(&host.folder).join("real").join(name);
    let output = host.run("pbcopy", &["-pboard", "general"], "text")?;
    let expected = format!("real {} -pboard general\ntext", real("pbcopy").display());
    assert_eq!(text(&output.stdout), expected);
    assert_eq!(output.status.code(), Some(7));
    let url = "https://example.com/";
    let output = host.run("xdg-open", &[url], "")?;
    let expected = format!("real {} {url}\n", real("xdg-open").display());
    assert_eq!(text(&output.stdout), expected);
    assert_eq!(output.status.code(), Some(7));
    // There is none: not found, as a shell says it.
    let output = host.run("pbpaste", &[], "")?;
    assert_eq!(output.status.code(), Some(127));
    assert!(text(&output.stderr).contains("no pbpaste on this host"));
    Ok(())
}

#[test]
fn without_an_ipad_the_real_program_runs() -> Outcome {
    let host = Host::new("alone")?;
    runs_the_real_one(&host)?;
    let _questions = host.window(json!({"ok": false}))?;
    runs_the_real_one(&host)?;
    // A window that is about to end.
    std::fs::remove_file(host.socket())?;
    let _questions = host.window(Value::Null)?;
    runs_the_real_one(&host)
}
