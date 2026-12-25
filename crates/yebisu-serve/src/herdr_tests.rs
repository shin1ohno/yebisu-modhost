use std::{error::Error as Any, os::unix::net::UnixListener, thread};

use super::*;

type Test = std::result::Result<(), Box<dyn Any>>;

/// Answers each request with the next line and returns what was asked.
fn answering(listener: UnixListener, lines: Vec<&'static str>) -> thread::JoinHandle<Vec<String>> {
    thread::spawn(move || {
        let mut asked = Vec::new();
        for line in lines {
            let Ok((stream, _)) = listener.accept() else {
                break;
            };
            let mut request = String::new();
            let _ = BufReader::new(&stream).read_line(&mut request);
            asked.push(request.trim().to_owned());
            let _ = (&stream).write_all(line.as_bytes());
        }
        asked
    })
}

#[test]
fn commands_and_status_are_lines() -> Test {
    let folder = tempfile::tempdir()?;
    let socket = folder.path().join("a.sock");
    let herdr = Herdr::new(socket.clone());
    assert!(matches!(herdr.shown(), Err(Error::NoWindow)));

    let listener = UnixListener::bind(&socket)?;
    let answers = vec![
        "{\"ok\": true}\n",
        "{\"layout\": \"main\", \"overlays\": [\"notes\", null], \"errors\": [\"mod x: broken\"]}\n",
        "{\"error\": \"no such command\"}\n",
        "",
    ];
    let peer = answering(listener, answers);
    let mut args = Map::new();
    args.insert("name".to_owned(), "main".into());
    herdr.run("layout.switch", &args)?;
    let shown = herdr.shown()?;
    assert_eq!(shown.layout, "main");
    assert_eq!(shown.overlays, ["notes"]);
    assert_eq!(shown.errors, ["mod x: broken"]);
    let refused = herdr.run("nonsense", &Map::new());
    assert!(matches!(refused, Err(Error::Herdr(why)) if why == "no such command"));
    assert!(matches!(herdr.quit(), Err(Error::NoWindow)));
    let asked = peer.join().map_err(|_| "the peer failed")?;
    let first: Value = serde_json::from_str(asked.first().ok_or("nothing was asked")?)?;
    let expected = json!({"do": "layout.switch", "args": {"name": "main"}});
    assert_eq!(first, expected);
    Ok(())
}
