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
    outbox.open(1);
    for n in 0..5 {
        outbox.post(pong(n));
    }
    outbox.show(1, shot(1, 10));
    outbox.post(pong(5));
    let work = take(&outbox, 1, true).ok_or("ended")?;
    assert_eq!(controls(&work), (0..6).map(pong).collect::<Vec<_>>());
    assert_eq!(work.shot.map(|shot| shot.scene.width), Some(10));
    Ok(())
}

#[test]
fn only_the_newest_scene_of_a_window_waits() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    outbox.open(1);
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
    outbox.open(1);
    outbox.show(1, shot(1, 10));
    outbox.close_window(1);
    let work = take(&outbox, 1, true).ok_or("ended")?;
    assert!(work.shot.is_none());
    assert!(matches!(work.items.front(), Some(Item::Closed(1))));
    Ok(())
}

#[test]
fn a_restart_forgets_what_was_for_the_old_size() -> Result<(), &'static str> {
    let outbox = Outbox::default();
    outbox.open(1);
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
    outbox.open(1);
    outbox.post(pong(1));
    outbox.open(2);
    assert!(take(&outbox, 1, true).is_none());
    // Scenes for the size of the old client are not for the new one.
    outbox.show(1, shot(1, 10));
    outbox.post(pong(2));
    let work = take(&outbox, 2, true);
    assert!(work.is_some_and(|work| work.shot.is_none() && controls(&work) == [pong(2)]));
    assert!(!outbox.close(1));
    assert!(outbox.is_attached());
    assert!(outbox.close(2));
    assert!(!outbox.is_attached());
}

#[test]
fn a_client_that_does_not_read_is_given_up() {
    let outbox = Outbox::default();
    outbox.open(1);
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
    outbox.open(1);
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
    outbox.open(1);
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
