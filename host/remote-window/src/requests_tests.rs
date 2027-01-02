//! What the client is told to open, and what waits for it.

use super::*;
use crate::outbox::Item;

fn file(path: &str, reveal: bool) -> HostControl {
    HostControl::OpenFile {
        path: path.to_owned(),
        reveal,
    }
}

#[test]
fn a_place_in_the_files_comes_as_a_path() {
    for (target, path) in [
        ("/etc/hosts", "/etc/hosts"),
        ("/not here", "/not here"),
        ("file:///etc/hosts", "/etc/hosts"),
        ("FILE://localhost/etc/ho%73ts#L3", "/etc/hosts"),
        ("file:///a%20b%zz%", "/a b%zz%"),
        // A folder, said once.
        ("/etc", "/etc/"),
        ("/etc/", "/etc/"),
        ("file:///etc", "/etc/"),
    ] {
        assert_eq!(open(target.to_owned(), false), file(path, false));
    }
    assert_eq!(open("/etc".to_owned(), true), file("/etc", true));
    assert_eq!(open("file:///etc".to_owned(), true), file("/etc", true));
}

#[test]
fn everything_else_is_an_address() {
    for url in [
        "https://example.com/a%20b",
        "mailto:someone@example.com",
        "file://elsewhere/etc/hosts",
        "file:///%ff",
        "file:",
        "",
    ] {
        let expected = HostControl::OpenUrl {
            url: url.to_owned(),
        };
        assert_eq!(open(url.to_owned(), false), expected);
    }
}

#[test]
fn a_program_notifies_the_next_client() -> std::io::Result<()> {
    let outbox = Arc::new(Outbox::default());
    let requests = Requests::new(outbox.clone(), Path::new("/nowhere/socket"));
    let (caller, _program) = UnixStream::pair()?;
    let notify = Request::Notify {
        title: "Built".to_owned(),
        body: String::new(),
        tag: "7".to_owned(),
    };
    // Not taken, so the host's own program runs too.
    assert_eq!(requests.answer(notify, &caller), Answer::default());
    let open = Request::Open {
        target: "https://a/".to_owned(),
        reveal: false,
    };
    assert_eq!(requests.answer(open, &caller), Answer::default());
    outbox.open(1, HostControl::Pong { n: 0 });
    let work = outbox.take(1, true, || {});
    let items = work.map(|work| work.items).unwrap_or_default();
    let titles = items.iter().filter_map(|item| match item {
        Item::Control(control) => match control.as_ref() {
            HostControl::Notify { title, .. } => Some(title.as_str()),
            HostControl::OpenUrl { .. } => Some("a link"),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(titles.collect::<Vec<_>>(), ["Built"]);
    Ok(())
}
