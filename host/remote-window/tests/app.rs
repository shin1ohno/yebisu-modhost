//! A whole GPUI app behind a socket: what a finger, a keyboard, a sleeping
//! iPad and a broken client do to it. Linux only, as the headless system below
//! the windows is.
#![cfg(target_os = "linux")]

mod support;

use std::time::Duration;

use support::{Client, Host, Outcome};
use yebisu_scene_wire::{
    ClientControl, FolderPage, HostControl, Kinds, Mods, Paint, Phase, Pick, ResyncReason,
    Viewport, limits::MAX_UNACKNOWLEDGED,
};

/// Not a test: the process that [`Host::start`] runs.
#[test]
#[ignore = "started by the other tests"]
fn the_app() -> Outcome {
    let Some(socket) = yebisu_remote_window::socket() else {
        return Ok(());
    };
    let system = gpui_linux::current_platform(true);
    support::app::run(yebisu_remote_window::platform(system, &socket)?);
    Ok(())
}

fn start(name: &str) -> Outcome<(Host, Client)> {
    let host = Host::start(name)?;
    let mut client = host.attach()?;
    client.wait_for("taps 0")?;
    Ok((host, client))
}

#[test]
fn a_window_fits_the_client_and_is_active_while_it_is_shown() -> Outcome {
    let (host, mut client) = start("fits")?;
    assert!(matches!(
        client.heard.first(),
        Some(HostControl::Hello { wire: 1, .. })
    ));
    let title = |control: &HostControl| match control {
        HostControl::Window { title, main, .. } => *main && title == "Test app",
        _ => false,
    };
    assert!(client.heard.iter().any(title));
    client.wait_for("active true")?;
    for text in ["size 800pxx600px@2", "Dark", "hovered false"] {
        assert!(client.shows(text), "{text}: {:?}", client.texts());
    }
    let win = client.front();
    client.send(ClientControl::Appearance {
        dark: false,
        reduce_motion: false,
    })?;
    client.wait_for("Light")?;

    // Turned: the new size arrives with the new epoch.
    let turned = Viewport {
        width: 1200,
        height: 1600,
        scale: 2.0,
    };
    client.decoder.begin(turned)?;
    client.send(ClientControl::Resize {
        width: 1200,
        height: 1600,
        scale: 2.0,
    })?;
    client.wait_for("size 600pxx800px@2")?;
    let frame = client.frame(win).ok_or("no frame")?;
    assert_eq!((frame.scene.width, frame.scene.height), (1200, 1600));

    // In the background nothing is painted; the taps still count.
    client.send(ClientControl::Visible { win, on: false })?;
    client.quiet(1)?;
    let before = client.frames.clone();
    client.tap("tap me")?;
    client.quiet(2)?;
    std::thread::sleep(Duration::from_millis(200));
    client.quiet(3)?;
    assert_eq!(client.frames, before);
    client.send(ClientControl::Visible { win, on: true })?;
    client.wait_for("taps 1")?;
    client.wait_for("active true")?;

    // Gone and back: the same window, as it was.
    drop(client);
    let mut client = host.attach()?;
    client.wait_for("taps 1")?;
    client.wait_for("active true")?;
    assert!(client.shows("size 800pxx600px@2"));
    Ok(())
}

/// As behind another app of a desktop: the app goes on, slowly, and tells the
/// person what it finds.
#[test]
fn without_a_client_the_app_looks_once_a_second() -> Outcome {
    let (host, mut client) = start("away")?;
    client.tap("spin")?;
    client.wait_for("turn 1")?;
    assert!(!client.shows("away 1"));
    drop(client);
    std::thread::sleep(Duration::from_millis(3200));
    let mut client = host.attach()?;
    client.wait_for("active true")?;
    let texts = client.texts();
    let away = texts.iter().find_map(|text| text.strip_prefix("away "));
    let (count, rest) = away.and_then(|away| away.split_once(' ')).ok_or("never")?;
    let count: u32 = count.parse()?;
    assert!((1..=5).contains(&count), "painted {count} times in 3.2 s");
    assert_eq!(rest, "visible true");
    let told = |control: &&HostControl| matches!(control, HostControl::Notify { tag, .. } if tag == "away");
    assert_eq!(client.heard.iter().filter(told).count(), 1);
    // The same where the iPad shows something else but stays connected.
    let win = client.front();
    client.send(ClientControl::Visible { win, on: false })?;
    let is_new = move |client: &Client| client.heard.iter().filter(told).count() > 1;
    client.until("told again", is_new)
}

#[test]
fn a_tap_a_hover_and_a_long_press() -> Outcome {
    let (_host, mut client) = start("touch")?;
    client.tap("tap me")?;
    client.wait_for("taps 1")?;
    client.wait_for("hovered true")?;
    // The pointer stays where the finger was, so what only shows on hover can
    // be tapped next. It was not there for the first tap.
    assert!(!client.shows("only on hover"));
    client.tap("a row")?;
    client.wait_for("only on hover")?;
    client.tap("only on hover")?;
    client.wait_for("taps 101")?;
    client.tap("tap me")?;
    client.wait_until_gone("only on hover")?;

    client.long_press("has a menu")?;
    client.wait_for("menu true")?;
    client.long_press("a row")?;
    client.wait_for("only on hover")?;
    client.long_press("has a tooltip")?;
    client.wait_for("the tooltip")?;
    assert!(client.shows("taps 102"));
    client.tap("tap me")?;
    client.wait_for("taps 103")?;
    client.wait_until_gone("the tooltip")?;

    let win = client.front();
    client.send(ClientControl::Leave { win })?;
    client.wait_for("hovered false")?;
    Ok(())
}

#[test]
fn a_drag_ends_when_the_client_goes() -> Outcome {
    let (host, mut client) = start("drag")?;
    let (win, x, y) = client.place("a handle")?;
    let to = |x: f32| ClientControl::Move {
        win,
        x,
        y,
        button: Some(Default::default()),
        mods: Mods::default(),
    };
    client.press(win, x, y)?;
    for step in 1..=20 {
        client.send(to(x + step as f32))?;
    }
    client.wait_for(&format!("dragged Some({:?})", x + 20.0))?;
    drop(client);
    let mut client = host.attach()?;
    client.wait_for("dragged None")?;
    Ok(())
}

#[test]
fn scrolling_and_the_end_of_it() -> Outcome {
    let (_host, mut client) = start("scroll")?;
    let (win, x, y) = client.place("line 3")?;
    let scroll = |dy: f32, phase| ClientControl::Scroll {
        win,
        x,
        y,
        dx: 0.0,
        dy,
        phase,
        mods: Mods::default(),
    };
    let more = |client: &Client| {
        let regions = client.frames.iter().flat_map(|frame| &frame.notes.regions);
        let mut regions = regions.filter(|region| region.kinds.has_any(Kinds::SCROLL));
        let kinds = regions
            .next()
            .map(|region| region.kinds)
            .unwrap_or_default();
        (
            kinds.has_any(Kinds::MORE_ABOVE),
            kinds.has_any(Kinds::MORE_BELOW),
        )
    };
    assert_eq!(more(&client), (false, true));
    client.send(scroll(-300.0, Phase::Began))?;
    client.wait_for("line 12")?;
    assert_eq!(more(&client), (true, true));
    // A spinner elsewhere keeps every picture different.
    client.tap("spin")?;
    client.wait_for("turn 1")?;
    let edge = HostControl::ScrollEdge { win };
    client.send(scroll(-400.0, Phase::Momentum))?;
    client.wait_for("line 25")?;
    assert!(!client.heard.contains(&edge));
    client.send(scroll(-5000.0, Phase::Momentum))?;
    client.wait_for("line 49")?;
    client.until("no more below", |client| more(client) == (true, false))?;
    client.send(scroll(-30.0, Phase::Momentum))?;
    client.until("the edge", |client| client.heard.contains(&edge))
}

#[test]
fn typing_composing_and_pasting() -> Outcome {
    let (_host, mut client) = start("keys")?;
    let win = client.front();
    let notes = |client: &Client| {
        let notes = client.frame(win).map(|frame| frame.notes.clone());
        notes
            .map(|notes| (notes.accepts_text, notes.caret))
            .unwrap_or_default()
    };
    assert_eq!(notes(&client), (false, None));
    let commit = |text: &str| ClientControl::Commit {
        win,
        text: text.to_owned(),
    };
    // Without a text field a character is a key.
    client.send(commit("j"))?;
    client.wait_for("keys j ")?;
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    client.key("a", Some("A"), shift)?;
    client.wait_for("keys j shift-a ")?;

    client.tap("text <>")?;
    client.until("a caret", |client| notes(client).0)?;
    let caret = notes(&client).1.ok_or("no caret")?;
    assert_eq!((caret.x, caret.h), (800, 60));
    client.key("b", Some("b"), Mods::default())?;
    client.wait_for("text <b>")?;
    // Keys of a composition are the input method's.
    client.send(ClientControl::Marked { win })?;
    client.key("k", Some("k"), Mods::default())?;
    client.send(commit("漢字"))?;
    client.wait_for("text <b漢字>")?;
    client.until("the caret", |client| {
        notes(client).1.is_some_and(|caret| caret.x == 860)
    })?;
    let control = Mods {
        ctrl: true,
        ..Mods::default()
    };
    // Command and Enter is what the field knows as Control and Enter here; a key
    // that nothing is bound to stays what it is.
    let command = Mods {
        cmd: true,
        ..Mods::default()
    };
    client.key("j", Some("j"), command)?;
    let last = |client: &Client, keys: &str| {
        let texts = client.texts();
        texts
            .iter()
            .any(|text| text.starts_with("keys ") && text.ends_with(keys))
    };
    client.until("the key", |client| last(client, " cmd-j "))?;
    // A shortcut types nothing, and neither does a key that was handled.
    client.key("c", Some("c"), control)?;
    client.key("escape", Some("\u{1b}"), Mods::default())?;
    client.send(ClientControl::Paste {
        win,
        text: "\npasted".to_owned(),
    })?;
    client.wait_for("text <b漢字")?;
    client.wait_for("pasted>")?;
    client.key("enter", Some("\n"), command)?;
    client.wait_for("text <submitted>")?;
    assert!(!last(&client, " cmd-enter "));
    Ok(())
}

#[test]
fn what_the_app_wants_from_the_device() -> Outcome {
    let (_host, mut client) = start("device")?;
    let wanted = [
        (
            "copy",
            HostControl::ClipboardWrite {
                text: "copied here".to_owned(),
            },
        ),
        (
            "a link",
            HostControl::OpenUrl {
                url: "https://example.com/".to_owned(),
            },
        ),
        (
            "a file",
            HostControl::OpenFile {
                path: "/etc/hosts".to_owned(),
                reveal: true,
            },
        ),
        (
            "tell",
            HostControl::Notify {
                tag: "tag".to_owned(),
                title: "Built".to_owned(),
                body: "in 3 s".to_owned(),
            },
        ),
        (
            "untell",
            HostControl::NotifyEnd {
                tag: "tag".to_owned(),
            },
        ),
    ];
    for (button, control) in wanted {
        client.tap(button)?;
        client.until(button, |client| client.heard.contains(&control))?;
    }
    client.send(ClientControl::NotifyOpen {
        tag: "tag".to_owned(),
    })?;
    client.wait_for("clicked tag")
}

/// Looks at a folder without a picker.
fn look(client: &mut Client, path: &str) -> Outcome<FolderPage> {
    let count = client.heard.len();
    client.send(ClientControl::Browse {
        id: 0,
        path: path.to_owned(),
        offset: 0,
    })?;
    let page = |client: &Client| {
        let mut heard = client.heard.iter().skip(count);
        heard.find_map(|control| match control {
            HostControl::Folder { id: 0, page } if page.path == path => Some(page.clone()),
            _ => None,
        })
    };
    client.until("an answer", |client| page(client).is_some())?;
    page(client).ok_or_else(|| "no answer".into())
}

/// The client can look at the folder of a file that the app wanted to show, as long
/// as this connection lasts.
#[test]
fn a_folder_the_app_opened_can_be_looked_at() -> Outcome {
    let (host, mut client) = start("look")?;
    let has_hosts = |page: &FolderPage| page.entries.iter().any(|entry| entry.name == "hosts");
    let page = look(&mut client, "/etc")?;
    assert!(page.entries.is_empty() && !page.error.is_empty());
    client.tap("a file")?;
    client.until("the file", |client| {
        let mut heard = client.heard.iter();
        heard.any(|control| matches!(control, HostControl::OpenFile { .. }))
    })?;
    let page = look(&mut client, "/etc")?;
    assert!(has_hosts(&page) && page.error.is_empty(), "{page:?}");
    let page = look(&mut client, "/")?;
    assert!(page.entries.is_empty() && !page.error.is_empty());
    drop(client);
    let mut client = host.attach()?;
    assert!(!has_hosts(&look(&mut client, "/etc")?));
    Ok(())
}

fn pickers(client: &Client) -> Vec<(u32, Pick)> {
    let heard = client.heard.iter();
    let picks = heard.filter_map(|control| match control {
        HostControl::Pick { id, pick } => Some((*id, pick.clone())),
        _ => None,
    });
    picks.collect()
}

#[test]
fn a_file_picker_waits_for_its_answer() -> Outcome {
    let (host, mut client) = start("pick")?;
    client.tap("pick many")?;
    client.until("a picker", |client| !pickers(client).is_empty())?;
    let expected = Pick {
        prompt: "Take".to_owned(),
        files: true,
        multiple: true,
        ..Pick::default()
    };
    assert_eq!(pickers(&client), [(1, expected.clone())]);
    // The iPad fell asleep over it.
    drop(client);
    let mut client = host.attach()?;
    client.until("the picker again", |client| !pickers(client).is_empty())?;
    assert_eq!(pickers(&client), [(1, expected)]);
    client.send(ClientControl::Browse {
        id: 1,
        path: "/etc".to_owned(),
        offset: 0,
    })?;
    let folder = |client: &Client| {
        client.heard.iter().any(|control| match control {
            HostControl::Folder { id: 1, page } => {
                page.entries.iter().any(|entry| entry.name == "hosts")
            }
            _ => false,
        })
    };
    client.until("a folder", folder)?;
    client.send(ClientControl::Picked {
        id: 1,
        paths: Some(vec!["/etc/hosts".to_owned(), "/etc/passwd".to_owned()]),
    })?;
    client.wait_for("picked [\"/etc/hosts\", \"/etc/passwd\"]")?;
    client.tap("pick one")?;
    client.until("another picker", |client| pickers(client).len() == 2)?;
    client.send(ClientControl::Picked { id: 2, paths: None })?;
    client.wait_for("picked cancelled")
}

#[test]
fn a_popup_and_a_second_window() -> Outcome {
    let (_host, mut client) = start("windows")?;
    let main = client.front();
    client.tap("popup")?;
    client.wait_for("other 320pxx180px")?;
    let popup = client.front();
    assert_eq!(client.windows, [(main, true), (popup, false)]);
    let size = client
        .frame(popup)
        .map(|frame| (frame.scene.width, frame.scene.height));
    assert_eq!(size, Some((640, 360)));
    // The popup has the keyboard, the window below is still painted.
    client.wait_for("active false")?;
    client.tap("tap the other")?;
    client.wait_for("other taps 1")?;
    client.tap("tap me")?;
    client.wait_for("taps 1")?;
    client.tap("close")?;
    client.until("the end", |client| client.windows == [(main, true)])?;
    client.wait_for("active true")?;

    // An ordinary window fills the client and covers the others.
    client.tap("window")?;
    client.wait_for("other 800pxx600px")?;
    let second = client.front();
    assert_eq!(client.windows.last(), Some(&(second, true)));
    client.tap("close")?;
    client.until("the first window again", |client| {
        client.windows == [(main, true)]
    })?;
    client.wait_for("active true")?;
    client.tap("tap me")?;
    client.wait_for("taps 2")
}

#[test]
fn pictures_wait_for_a_slow_client() -> Outcome {
    let (_host, mut client) = start("slow")?;
    client.tap("spin")?;
    client.wait_for("turn 1")?;
    client.acknowledges = false;
    let last = client
        .frames
        .iter()
        .map(|frame| frame.id)
        .max()
        .unwrap_or(0);
    client.quiet(1)?;
    std::thread::sleep(Duration::from_millis(300));
    client.quiet(2)?;
    let newest = client
        .frames
        .iter()
        .map(|frame| frame.id)
        .max()
        .unwrap_or(0);
    // A few may be on their way, whatever the app does meanwhile.
    let most = MAX_UNACKNOWLEDGED as u32;
    assert!(newest <= last + most, "{newest} after {last}");
    // The client lost everything: the picture comes again, whole.
    let resync = client.decoder.resync(ResyncReason::LostState)?;
    client.frames.clear();
    client.acknowledges = true;
    client.raw(&resync)?;
    client.wait_for("tap me")
}

/// Two windows that move all the time, and a client that lets one picture go at
/// a time.
#[test]
fn windows_take_turns() -> Outcome {
    let (_host, mut client) = start("turns")?;
    client.tap("spin")?;
    client.tap("popup")?;
    client.wait_for("tap the other")?;
    client.tap("tap the other")?;
    client.wait_for("other turn 1")?;
    client.acknowledges = false;
    client.until("as many as may be on their way", |client| {
        client.unsaid.len() == MAX_UNACKNOWLEDGED
    })?;
    let windows: Vec<u32> = client.windows.iter().map(|(window, _)| *window).collect();
    let mut pictures = vec![0; windows.len()];
    for _ in 0..40 {
        let bytes = client.unsaid.pop_front().ok_or("no picture came")?;
        client.raw(&bytes)?;
        client.until("the next picture", |client| {
            client.unsaid.len() == MAX_UNACKNOWLEDGED
        })?;
        let shown = client.frames.last().map(|frame| frame.scene.window);
        for (window, count) in windows.iter().zip(&mut pictures) {
            *count += usize::from(shown == Some(*window));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let least = pictures.iter().min();
    assert!(least >= Some(&10), "{pictures:?} pictures");
    Ok(())
}

/// The person looks at the client or not, whichever window is in front.
#[test]
fn a_window_that_was_covered_in_the_background_is_painted_again() -> Outcome {
    let (_host, mut client) = start("covered")?;
    let first = client.front();
    client.send(ClientControl::Visible {
        win: first,
        on: false,
    })?;
    client.quiet(1)?;
    let before = client.frames.clone();
    client.tap("window")?;
    client.quiet(2)?;
    std::thread::sleep(Duration::from_millis(200));
    client.quiet(3)?;
    // Nobody looks at the new one either.
    assert!(client.frames == before);
    client.send(ClientControl::Visible {
        win: client.front(),
        on: true,
    })?;
    client.wait_for("other 800pxx600px")?;
    client.tap("close")?;
    client.until("the first window again", |client| {
        client.windows == [(first, true)]
    })?;
    client.wait_for("active true")?;
    client.tap("tap me")?;
    client.wait_for("taps 1")
}

#[test]
fn a_picture_has_every_kind_of_paint() -> Outcome {
    let (_host, client) = start("paint")?;
    let scene = &client.frame(client.front()).ok_or("no frame")?.scene;
    let has = |wanted: fn(&Paint) -> bool| scene.ops.iter().any(|op| wanted(&op.paint));
    assert!(has(|paint| matches!(
        paint,
        Paint::Mask { matrix: None, .. }
    )));
    assert!(has(|paint| matches!(paint, Paint::Fill { .. })));
    assert!(has(|paint| matches!(paint, Paint::Path { .. })));
    assert!(has(|paint| {
        let gradient =
            |background: &_| matches!(background, yebisu_scene_wire::Background::Linear { .. });
        matches!(paint, Paint::Quad { background, .. } if gradient(background))
    }));
    Ok(())
}

/// Input a real client never sends. The app has to live through all of it.
#[test]
fn nothing_a_client_says_ends_the_app() -> Outcome {
    let (mut host, mut client) = start("abuse")?;
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |max: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % max
    };
    let texts = [
        "",
        "\0",
        "a",
        "漢",
        "\u{202e}",
        "🇯🇵👩‍👩‍👧",
        "enter",
        "f35",
        "\n",
    ];
    let numbers = [0.0, -1.0, 65_536.0, -65_536.0, 0.001, 400.0, 199.5];
    for _ in 0..3000 {
        let win = [0, 1, 2, 3, u32::MAX][next(5) as usize];
        let (x, y) = (numbers[next(7) as usize], numbers[next(7) as usize]);
        let text = texts[next(9) as usize].repeat(1 + next(3) as usize);
        let (on, id) = (next(2) == 0, next(4) as u32);
        let mods = Mods {
            ctrl: next(4) == 0,
            alt: next(4) == 0,
            shift: next(4) == 0,
            cmd: next(4) == 0,
            function: next(9) == 0,
        };
        let button = [
            yebisu_scene_wire::Button::Left,
            yebisu_scene_wire::Button::Right,
            yebisu_scene_wire::Button::Middle,
        ][next(3) as usize];
        let clicks = [1, 2, 255][next(3) as usize];
        let phase = [Phase::Began, Phase::Moved, Phase::Momentum, Phase::Ended][next(4) as usize];
        client.send(match next(20) {
            0..3 => ClientControl::Press {
                win,
                x,
                y,
                button,
                clicks,
                mods,
            },
            3..6 => ClientControl::Release {
                win,
                x,
                y,
                button,
                clicks,
                mods,
            },
            6 => ClientControl::Move {
                win,
                x,
                y,
                button: on.then_some(button),
                mods,
            },
            7 => ClientControl::Leave { win },
            8..10 => ClientControl::Scroll {
                win,
                x,
                y,
                dx: y,
                dy: x,
                phase,
                mods,
            },
            10 => ClientControl::LongPress { win, x, y },
            11 => ClientControl::KeyDown {
                win,
                key: text.clone(),
                text: Some(text),
                repeat: on,
                mods,
            },
            12 => ClientControl::KeyUp {
                win,
                key: text,
                mods,
            },
            13 => ClientControl::Modifiers { win, mods },
            14 => ClientControl::Commit { win, text },
            15 => {
                if on {
                    ClientControl::Marked { win }
                } else {
                    ClientControl::Unmark { win }
                }
            }
            16 => ClientControl::Paste { win, text },
            17 => ClientControl::Visible { win, on },
            18 => ClientControl::Picked {
                id,
                paths: on.then(|| vec![text]),
            },
            _ => ClientControl::Browse {
                id,
                path: text,
                offset: u32::MAX,
            },
        })?;
    }
    for win in 1..=client.front() {
        client.send(ClientControl::Visible { win, on: true })?;
    }
    client.quiet(1)?;
    assert!(!host.has_ended()?);
    // Bytes that are no messages end the link, not the app.
    client.raw(&[0xff; 100])?;
    let mut client = host.attach()?;
    client.wait_for("tap me")?;
    client.wait_for("active true")?;
    Ok(())
}
