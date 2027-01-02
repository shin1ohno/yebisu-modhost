//! The gallery over `attach`: nothing of an entry reaches the app before exactly
//! its content was approved, and removing takes everything away again.

mod support;

use std::fs;

use support::{
    Host,
    client::{Client, Test},
};
use yebisu_scene_wire::{GalleryAnswer, GalleryAsk, GalleryFacts, GalleryItem, GalleryKind};

/// The stand-in. `yebisu-window` of the test host is a script that runs it.
#[test]
#[ignore = "is a program of the other tests"]
fn window_program() {
    if std::env::var_os("YEBISU_REMOTE").is_some()
        && let Err(error) = support::window::run()
    {
        eprintln!("the stand-in failed: {error}");
        std::process::exit(9);
    }
}

const NOTES: &str = "exec('git', ['status']); fetch('https://api.example.net/v1')";

fn publish_notes(host: &mut Host, script: &str) -> Test<String> {
    host.publish(
        "mods",
        "me/notes",
        &[
            ("mods/notes/main.js", script),
            ("mods/notes/mod.json", "{\"title\": \"Notes\", \"place\": \"none\", \"overlay\": {\"width\": 400}}"),
            ("README.md", "# Notes\n\nA window with notes.\n\n## License\n\nMIT\n\n```sh\nbrew install no-such-program\n```\n"),
        ],
    )
}

fn publish_cozy(host: &mut Host) -> Test<String> {
    let layout = "{\"type\": \"column\", \"children\": [{\"type\": \"block\", \"id\": \"bar\", \"content\": {\"mod\": \"bar\"}}, {\"type\": \"block\", \"id\": \"t\", \"content\": {\"tab\": true}}]}";
    host.publish(
        "layouts",
        "you/cozy",
        &[
            ("layouts/cozy.json", layout),
            ("mods/bar/main.js", "export default 1"),
        ],
    )
}

fn list(
    client: &mut Client,
    query: &str,
    installed: bool,
    offset: u32,
    limit: u16,
) -> Test<(u32, Vec<GalleryItem>)> {
    let ask = GalleryAsk::List {
        kind: None,
        query: query.to_owned(),
        installed,
        offset,
        limit,
    };
    match client.gallery(ask)?.0 {
        GalleryAnswer::List { total, items, .. } => Ok((total, items)),
        other => Err(format!("no list: {other:?}").into()),
    }
}

fn approval(answer: GalleryAnswer) -> Test<(String, Vec<String>, Box<GalleryFacts>)> {
    match answer {
        GalleryAnswer::Approval {
            statement,
            needs,
            facts,
            ..
        } => Ok((statement, needs, facts)),
        other => Err(format!("it did not ask: {other:?}").into()),
    }
}

fn done(answer: GalleryAnswer) -> Test<(GalleryItem, Vec<String>, Vec<String>)> {
    match answer {
        GalleryAnswer::Done { item, ways, notes } => Ok((item, ways, notes)),
        other => Err(format!("not done: {other:?}").into()),
    }
}

fn install(client: &mut Client, key: &str) -> Test<(GalleryItem, Vec<String>, Vec<String>)> {
    let key = key.to_owned();
    let (_, _, facts) = approval(client.gallery(GalleryAsk::Install { key: key.clone() })?.0)?;
    let hash = facts.hash;
    done(client.gallery(GalleryAsk::Approve { key, hash })?.0)
}

#[test]
fn entries_are_listed_read_approved_installed_used_and_removed() -> Test {
    let mut host = Host::new()?;
    let notes = publish_notes(&mut host, NOTES)?;
    let cozy = publish_cozy(&mut host)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let before = host.app_files()?;

    // List, search, pages.
    let (total, items) = list(&mut client, "", false, 0, 200)?;
    assert_eq!((total, items.len()), (4, 4));
    let (total, page) = list(&mut client, "", false, 1, 2)?;
    assert_eq!(total, 4);
    assert_eq!(page, items[1..3]);
    let (total, found) = list(&mut client, "window NOTES", false, 0, 10)?;
    assert_eq!(total, 0, "{found:?}");
    let (_, found) = list(&mut client, "NOTES about", false, 0, 10)?;
    assert_eq!(found.first().map(|item| item.key.as_str()), Some(&*notes));

    // Reading an entry runs and installs nothing.
    let details = client
        .gallery(GalleryAsk::Details { key: notes.clone() })?
        .0;
    let GalleryAnswer::Details {
        item, facts, needs, ..
    } = details
    else {
        return Err(format!("no details: {details:?}").into());
    };
    assert_eq!((item.author.as_str(), item.installed), ("me", false));
    assert_eq!(facts.runs, ["git"]);
    assert_eq!(facts.hosts, ["api.example.net"]);
    assert_eq!(facts.licence, "MIT, says its README.md");
    assert!(!facts.approved && !facts.writes_files);
    let tool = facts.tools.first().ok_or("no tool")?;
    assert_eq!(tool.command, "brew install no-such-program");
    assert!(tool.missing);
    assert!(
        needs.iter().any(|need| need.contains("no-such-program")),
        "{needs:?}"
    );
    assert_eq!(host.app_files()?, before);

    // Installing asks first, and an approval of something else counts nothing.
    let ask = GalleryAsk::Install { key: notes.clone() };
    let (statement, _, asked) = approval(client.gallery(ask.clone())?.0)?;
    assert!(statement.contains("There is no sandbox"), "{statement}");
    assert_eq!(asked.hash, facts.hash);
    let wrong = GalleryAsk::Approve {
        key: notes.clone(),
        hash: "0".repeat(64),
    };
    approval(client.gallery(wrong)?.0)?;
    approval(client.gallery(ask.clone())?.0)?;
    assert_eq!(host.app_files()?, before);
    assert!(!host.app("mods/notes").exists());

    // With the right one it is installed and opens.
    let right = GalleryAsk::Approve {
        key: notes.clone(),
        hash: asked.hash.clone(),
    };
    let (item, ways, _) = done(client.gallery(right)?.0)?;
    assert!(item.installed && !item.open && !item.stopped);
    assert_eq!(ways.first().map(String::as_str), Some("As a dialog: notes"));
    let open = GalleryAsk::Open {
        key: notes.clone(),
        way: 0,
    };
    let (item, _, _) = done(client.gallery(open.clone())?.0)?;
    assert!(item.open);
    client.until_text("dialog notes: 0 taps")?;
    client.tap("dialog notes")?;
    client.until_text("dialog notes: 1 taps")?;
    done(client.gallery(GalleryAsk::Close { key: notes.clone() })?.0)?;
    client.until("no dialog", |client| !client.shows("dialog"))?;

    // A layout beside it.
    let (_, ways, _) = install(&mut client, &cozy)?;
    assert_eq!(ways, ["Layout cozy"]);
    let open = GalleryAsk::Open {
        key: cozy.clone(),
        way: 0,
    };
    done(client.gallery(open)?.0)?;
    client.until_text("layout cozy: 0 taps")?;
    let (total, items) = list(&mut client, "", true, 0, 10)?;
    assert_eq!(total, 2);
    let is_open: Vec<bool> = items.iter().map(|item| item.open).collect();
    assert!(
        is_open.contains(&true) && is_open.contains(&false),
        "{items:?}"
    );

    // Removing both leaves nothing. The answer comes over the link that asked,
    // though the window ends meanwhile.
    for key in [&cozy, &notes] {
        let (item, _, _) = done(client.gallery(GalleryAsk::Remove { key: key.clone() })?.0)?;
        assert!(!item.installed && !item.open);
        client.until("the end", |client| client.is_over)?;
        client = host.attach()?;
        client.until_text("layout main")?;
    }
    assert_eq!(host.app_files()?, before);
    // And the approval is gone too.
    approval(client.gallery(ask)?.0)?;
    Ok(())
}

#[test]
fn an_update_asks_again() -> Test {
    let mut host = Host::new()?;
    let key = publish_notes(&mut host, "export default 1")?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &key)?;
    let script = host.app("mods/notes/main.js");
    assert_eq!(fs::read_to_string(&script)?, "export default 1");

    // Another commit with the same mod needs no new approval.
    host.publish("mods", "me/notes", &[("CHANGELOG.md", "none")])?;
    host.forget_index()?;
    let (_, items) = list(&mut client, "", true, 0, 10)?;
    assert!(items.first().is_some_and(|item| item.update), "{items:?}");
    done(client.gallery(GalleryAsk::Install { key: key.clone() })?.0)?;
    client.until("the end", |client| client.is_over)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let (_, items) = list(&mut client, "", true, 0, 10)?;
    assert!(items.first().is_some_and(|item| !item.update), "{items:?}");

    // Other code does, and until then the old one stays.
    publish_notes(&mut host, "export default 2")?;
    host.forget_index()?;
    list(&mut client, "", true, 0, 10)?;
    let ask = GalleryAsk::Install { key: key.clone() };
    let (_, _, facts) = approval(client.gallery(ask)?.0)?;
    assert_eq!(fs::read_to_string(&script)?, "export default 1");
    let hash = facts.hash;
    done(client.gallery(GalleryAsk::Approve { key, hash })?.0)?;
    assert_eq!(fs::read_to_string(&script)?, "export default 2");
    Ok(())
}

#[test]
fn stopped_code_is_gone_until_it_is_started() -> Test {
    let mut host = Host::new()?;
    let key = publish_notes(&mut host, "export default 1")?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &key)?;
    let folder = host.app("mods/notes");
    assert!(folder.exists());

    // One entry.
    let stop = GalleryAsk::Stop {
        key: Some(key.clone()),
    };
    let (item, _, _) = done(client.gallery(stop)?.0)?;
    assert!(item.installed && item.stopped && !folder.exists());
    client.until("the end", |client| client.is_over)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let open = GalleryAsk::Open {
        key: key.clone(),
        way: 0,
    };
    let refused = client.gallery(open)?.0;
    assert!(
        matches!(refused, GalleryAnswer::Failed { .. }),
        "{refused:?}"
    );
    // Approved before, so nobody is asked.
    let start = GalleryAsk::Start {
        key: Some(key.clone()),
    };
    let (item, _, _) = done(client.gallery(start)?.0)?;
    assert!(!item.stopped && folder.exists());

    // Everything, also over a new start of the program, and new entries too.
    let (answer, _) = client.gallery(GalleryAsk::Stop { key: None })?;
    assert_eq!(answer, GalleryAnswer::All { stopped: true });
    assert!(!folder.exists());
    host.command(&["stop"]).output()?;
    let cozy = publish_cozy(&mut host)?;
    host.forget_index()?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    assert!(!folder.exists());
    install(&mut client, &cozy)?;
    assert!(!host.app("mods/bar").exists() && !host.app("layouts/cozy.json").exists());
    let (answer, _) = client.gallery(GalleryAsk::Start { key: None })?;
    assert_eq!(answer, GalleryAnswer::All { stopped: false });
    assert!(folder.exists() && host.app("mods/bar").exists());
    let (_, items) = list(&mut client, "", true, 0, 10)?;
    assert_eq!(items.iter().filter(|item| !item.stopped).count(), 2);
    assert_eq!(
        items
            .iter()
            .filter(|item| item.kind == GalleryKind::Layout)
            .count(),
        1
    );
    Ok(())
}

#[test]
fn code_that_nobody_approved_is_taken_out_before_the_window_starts() -> Test {
    let mut host = Host::new()?;
    let key = publish_notes(&mut host, "export default 1")?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &key)?;
    host.command(&["stop"]).output()?;
    // As if the program had been cut off between two writes.
    let state = host.state("gallery.json");
    let mut decided: serde_json::Value = serde_json::from_slice(&fs::read(&state)?)?;
    decided["approved"][&key] = "0".repeat(64).into();
    fs::write(&state, decided.to_string())?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    assert!(!host.app("mods/notes").exists(), "{}", host.log());
    let (_, items) = list(&mut client, "", true, 0, 10)?;
    assert!(items.first().is_some_and(|item| item.stopped), "{items:?}");
    Ok(())
}

#[test]
fn without_a_network_the_gallery_works_from_what_is_here() -> Test {
    let mut host = Host::new()?;
    let key = publish_notes(&mut host, "export default 1")?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    install(&mut client, &key)?;
    fs::rename(host.path("gallery"), host.path("gone"))?;
    fs::rename(host.path("repositories"), host.path("gone-too"))?;
    host.forget_index()?;
    let ask = GalleryAsk::List {
        kind: Some(GalleryKind::Mod),
        query: String::new(),
        installed: false,
        offset: 0,
        limit: 10,
    };
    let answer = client.gallery(ask)?.0;
    let GalleryAnswer::List { total, stale, .. } = &answer else {
        return Err(format!("no list: {answer:?}").into());
    };
    assert_eq!((*total, stale.as_str()), (2, "2026-12-25"));
    // Its files are here, so stopping and starting needs nobody.
    let all = GalleryAsk::Stop { key: None };
    client.gallery(all)?;
    client.until("the end", |client| client.is_over)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    client.gallery(GalleryAsk::Start { key: None })?;
    assert!(host.app("mods/notes").exists(), "{}", host.log());
    Ok(())
}

#[test]
fn refresh_writes_down_what_came_of_new_entries() -> Test {
    let mut host = Host::new()?;
    publish_notes(&mut host, "export default 1")?;
    let cage = host.path("cage");
    support::put(
        &cage,
        "#!/bin/sh\nshift 3\ngrep -q default \"$1/main.js\" || { echo 'it has no view' >&2; exit 1; }\n",
    )?;
    fs::set_permissions(&cage, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    let cage = cage.display().to_string();
    let refresh = |host: &Host| -> Test<String> {
        let out = host.command(&["refresh", "--sandbox", &cage]).output()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(String::from_utf8(out.stdout)?)
    };
    let said = refresh(&host)?;
    assert!(
        said.contains("mods:me/notes/: Loads. As a dialog: notes."),
        "{said}"
    );
    assert!(said.contains("tried 3"), "{said}");
    assert!(refresh(&host)?.contains("tried 0"));
    publish_notes(&mut host, "broken")?;
    let said = refresh(&host)?;
    assert!(said.contains("Fails: notes: it has no view"), "{said}");
    // Nothing of it was installed, and the list tells.
    assert!(!host.app("mods").exists());
    let mut client = host.attach()?;
    let (_, items) = list(&mut client, "notes", false, 0, 1)?;
    let tried = items.first().map(|item| item.tried.as_str());
    assert_eq!(tried, Some("Fails: notes: it has no view"));
    Ok(())
}
