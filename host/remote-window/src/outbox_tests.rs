//! Order, the newest scene, and the end of a link.

use std::{cell::Cell, thread, time::Instant};

use super::*;

const VIEWPORT: Viewport = Viewport {
    width: 100,
    height: 80,
    scale: 2.0,
};

fn shot(window: u32, width: u16) -> Shot {
    let scene = Scene {
        window,
        width,
        ..Scene::default()
    };
    Shot {
        scene: Arc::new(scene),
        notes: Arc::default(),
        after_fling: false,
    }
}

fn pong(n: u32) -> HostControl {
    HostControl::Pong { n }
}

fn hello() -> HostControl {
    pong(1000)
}

fn take(outbox: &Outbox, link: u64, ready: bool) -> Option<Work> {
    outbox.take(link, ready, || {})
}

fn controls(work: &Work) -> Vec<HostControl> {
    let items = work.items.iter();
    let controls = items.filter_map(|item| match item {
        Item::Control(control) => Some((**control).clone()),
        _ => None,
    });
    controls.collect()
}

#[test]
fn control_messages_come_in_order_and_before_the_scene() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    outbox.open(1, hello());
    for n in 0..5 {
        outbox.post(pong(n));
    }
    outbox.show(1, shot(1, 10));
    outbox.post(pong(5));
    let work = take(&outbox, 1, true).ok_or("ended")?;
    let expected: Vec<_> = [hello()].into_iter().chain((0..6).map(pong)).collect();
    assert_eq!(controls(&work), expected);
    assert_eq!(work.shot.map(|shot| shot.scene.width), Some(10));
    Ok(())
}

#[test]
fn only_the_newest_scene_of_a_window_waits() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    outbox.open(1, hello());
    let fling = Shot {
        after_fling: true,
        ..shot(1, 10)
    };
    outbox.show(1, fling);
    outbox.show(1, shot(2, 20));
    outbox.show(1, shot(1, 30));
    outbox.post(pong(0));
    // Not ready: the message goes, the scenes stay.
    let work = take(&outbox, 1, false).ok_or("ended")?;
    assert!(work.shot.is_none());
    let first = take(&outbox, 1, true).and_then(|work| work.shot);
    let second = take(&outbox, 1, true).and_then(|work| work.shot);
    let first = first.ok_or("no scene")?;
    assert_eq!((first.scene.window, first.scene.width), (2, 20));
    let second = second.ok_or("no scene")?;
    assert_eq!((second.scene.window, second.scene.width), (1, 30));
    // The step of the fling was in the scene that was replaced.
    assert!(second.after_fling);
    Ok(())
}

#[test]
fn a_closed_window_shows_nothing_more() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    outbox.open(1, hello());
    outbox.show(1, shot(1, 10));
    outbox.close_window(1);
    let work = take(&outbox, 1, true).ok_or("ended")?;
    assert!(work.shot.is_none());
    assert!(matches!(work.items.back(), Some(Item::Closed(1))));
    Ok(())
}

#[test]
fn a_restart_forgets_what_was_for_the_old_size() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    outbox.open(1, hello());
    outbox.show(1, shot(1, 10));
    outbox.acknowledge(1, 1, 3);
    outbox.acknowledge(1, 1, 4);
    let restart = Restart {
        epoch: 2,
        viewport: VIEWPORT,
    };
    outbox.restart(1, restart);
    outbox.acknowledge(1, 2, 1);
    let work = take(&outbox, 1, true).ok_or("ended")?;
    assert_eq!(work.restart, Some(restart));
    assert_eq!(work.acknowledged, [(2, 1)]);
    assert!(work.shot.is_none());
    Ok(())
}

#[test]
fn a_new_link_ends_the_old_one() {
    let outbox = Outbox::default();
    assert!(!outbox.is_attached());
    outbox.post(pong(0));
    outbox.open(1, hello());
    outbox.post(pong(1));
    outbox.open(2, hello());
    assert!(take(&outbox, 1, true).is_none());
    // Scenes for the size of the old client are not for the new one.
    outbox.show(1, shot(1, 10));
    outbox.post(pong(2));
    let work = take(&outbox, 2, true);
    let expected = [hello(), pong(2)];
    assert!(work.is_some_and(|work| work.shot.is_none() && controls(&work) == expected));
    assert!(!outbox.close(1));
    assert!(outbox.is_attached());
    assert!(outbox.close(2));
    assert!(!outbox.is_attached());
}

#[test]
fn a_client_that_does_not_read_is_given_up() {
    let outbox = Outbox::default();
    outbox.open(1, hello());
    for n in 0..=MAX_ITEMS as u32 {
        outbox.post(pong(n));
    }
    assert!(take(&outbox, 1, true).is_none());
    // The reader still finds its link and reports the end.
    assert!(outbox.close(1));
}

#[test]
fn painting_waits_until_a_scene_would_leave() {
    let outbox = Arc::new(Outbox::default());
    outbox.open(1, hello());
    assert!(take(&outbox, 1, false).is_some());
    assert!(!outbox.wants_scene(1));
    let (told, hears) = std::sync::mpsc::channel();
    let writer = {
        let outbox = outbox.clone();
        thread::spawn(move || {
            let calls = Cell::new(0);
            let work = outbox.take(1, true, || {
                calls.set(calls.get() + 1);
                let _ = told.send(());
            });
            (work.and_then(|work| work.shot).is_some(), calls.get())
        })
    };
    assert!(hears.recv().is_ok());
    assert!(outbox.wants_scene(1));
    assert!(!outbox.wants_scene(2));
    outbox.show(1, shot(1, 10));
    assert_eq!(writer.join().ok(), Some((true, 1)));
    // The writer is busy with it.
    assert!(!outbox.wants_scene(1));
}

#[test]
fn flushing_waits_for_the_writer_but_not_for_ever() {
    let outbox = Outbox::default();
    outbox.open(1, hello());
    outbox.show(1, shot(1, 10));
    let start = Instant::now();
    outbox.flush(1, Duration::from_millis(30));
    assert!(start.elapsed() >= Duration::from_millis(30));
    // Another link's is none of ours.
    outbox.flush(2, Duration::from_secs(60));
    thread::scope(|scope| {
        scope.spawn(|| {
            assert!(take(&outbox, 1, true).is_some_and(|work| work.shot.is_some()));
            // Written, and ready for the next.
            assert!(take(&outbox, 1, true).is_none());
        });
        outbox.flush(1, Duration::from_secs(60));
        assert!(outbox.wants_scene(1));
        outbox.close(1);
    });
    assert!(start.elapsed() < Duration::from_secs(30));
}

fn notify(tag: &str, title: &str) -> HostControl {
    HostControl::Notify {
        tag: tag.to_owned(),
        title: title.to_owned(),
        body: String::new(),
    }
}

fn end(tag: &str) -> HostControl {
    HostControl::NotifyEnd {
        tag: tag.to_owned(),
    }
}

fn heard(outbox: &Outbox, link: u64) -> Vec<HostControl> {
    outbox.open(link, hello());
    let work = take(outbox, link, true);
    work.map(|work| controls(&work)).unwrap_or_default()
}

#[test]
fn notifications_wait_for_the_next_client() {
    let outbox = Outbox::default();
    outbox.post(notify("a", "builds"));
    outbox.post(notify("b", "asks"));
    outbox.post(notify("", "one"));
    outbox.post(notify("", "two"));
    // Everything else is about a moment that has passed.
    outbox.post(pong(0));
    outbox.post(notify("a", "built"));
    outbox.post(end("b"));
    // The end too: a client may have seen the beginning.
    let expected = [
        hello(),
        notify("", "one"),
        notify("", "two"),
        notify("a", "built"),
        end("b"),
    ];
    assert_eq!(heard(&outbox, 1), expected);
    // Told once, and what a client heard itself is not told again.
    outbox.post(notify("c", "seen"));
    assert_eq!(heard(&outbox, 2), [hello()]);
    outbox.close(2);
    outbox.post(notify("0", "first"));
    outbox.post(end("gone"));
    for n in 1..=MAX_NOTICES {
        outbox.post(notify(&n.to_string(), "many"));
    }
    let heard = heard(&outbox, 3);
    assert_eq!(heard.len(), 1 + MAX_NOTICES);
    assert_eq!(heard.get(1), Some(&notify("1", "many")));
}

#[test]
fn every_client_hears_of_the_badge_that_stands() {
    let badge = |text: &str| HostControl::Badge {
        text: text.to_owned(),
    };
    let outbox = Outbox::default();
    outbox.post(badge("2"));
    outbox.post(badge("3"));
    outbox.post(notify("a", "waits"));
    let expected = [hello(), badge("3"), notify("a", "waits")];
    assert_eq!(heard(&outbox, 1), expected);
    outbox.close(1);
    assert_eq!(heard(&outbox, 2), [hello(), badge("3")]);
    outbox.post(badge(""));
    assert_eq!(heard(&outbox, 3), [hello()]);
}

/// What a link was asked to open is for that link alone.
#[test]
fn opened_folders_belong_to_their_link() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    let open = |path: &str, reveal| {
        outbox.post(HostControl::OpenFile {
            path: path.to_owned(),
            reveal,
        });
    };
    let opened = |link| -> Vec<String> {
        let folders = outbox.opened(link).into_iter();
        folders.map(|it| it.display().to_string()).collect()
    };
    // Nobody is there to hear it.
    open("/before/", false);
    outbox.open(1, hello());
    assert!(opened(1).is_empty());
    open("/a/b/", false);
    open("/a/file", false);
    open("/c/file", true);
    open("/", true);
    open("/a/b/", false);
    assert_eq!(opened(1), ["/c", "/", "/a/b"]);
    assert!(opened(2).is_empty());
    for at in 0..MAX_OPENED {
        open(&format!("/many/{at}/"), false);
    }
    assert_eq!(opened(1).len(), MAX_OPENED);
    assert_eq!(opened(1).first().map(String::as_str), Some("/many/0"));

    outbox.open(2, hello());
    assert!(opened(1).is_empty() && opened(2).is_empty());
    outbox.answer(1, pong(1));
    outbox.answer(2, pong(2));
    let work = take(&outbox, 2, false).ok_or("ended")?;
    assert_eq!(controls(&work), [hello(), pong(2)]);
    Ok(())
}
