//! What the writer does with work: starting over, waiting, giving up.

use std::sync::Arc;

use yebisu_scene_wire::{
    Area, FrameDecoder, MessageType, Notes, Op, Paint, Rect, Rgba, Update,
    limits::{MAX_MASKS, MAX_UNACKNOWLEDGED},
    read_message,
};

use super::*;

type Outcome<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const VIEWPORT: Viewport = Viewport {
    width: 200,
    height: 160,
    scale: 2.0,
};

/// A scene of `count` fills, told apart by `shade`.
fn shot(count: usize, shade: u8) -> Shot {
    let ops = (0..count).map(|at| {
        let (x, y) = ((at % 200) as u16, (at / 200) as u16);
        Op {
            clip: Area { x, y, w: 1, h: 1 },
            group: false,
            // A shape that keeps its own clip.
            paint: Paint::Shadow {
                shape: Rect::from_edges(0, 0, 200, 160),
                radii: [yebisu_scene_wire::Fix::ZERO; 4],
                sigma: yebisu_scene_wire::Fix::ZERO,
                color: Rgba::new(shade, 0, 0, 255),
                inset: None,
            },
        }
    });
    let scene = Scene {
        window: 1,
        width: 200,
        height: 160,
        scale: 2.0,
        ops: ops.collect(),
        ..Scene::default()
    };
    Shot {
        scene: Arc::new(scene),
        notes: Arc::new(Notes::default()),
        after_fling: false,
    }
}

/// Frames as their id and how many operations they have, and messages.
type Told = (Vec<(u32, usize)>, Vec<HostControl>);

struct Link {
    teller: Teller,
    decoder: FrameDecoder,
}

impl Link {
    fn new() -> Outcome<Self> {
        let start = Restart {
            epoch: 1,
            viewport: VIEWPORT,
        };
        let mut link = Self {
            teller: Teller::new(Box::new(Binary::new(start)?), VIEWPORT),
            decoder: FrameDecoder::new(VIEWPORT)?,
        };
        let window = HostControl::Window {
            win: 1,
            title: String::new(),
            main: true,
        };
        let mut work = Work::default();
        work.items.push_back(Item::Main(1));
        work.items.push_back(Item::Control(Box::new(window)));
        link.tell(work)?;
        Ok(link)
    }

    fn tell(&mut self, work: Work) -> Outcome<Told> {
        let mut bytes = Vec::new();
        self.teller.tell(work, &mut bytes)?;
        let (mut frames, mut controls) = (Vec::new(), Vec::new());
        let mut stream = bytes.as_slice();
        while let Some(message) = read_message(&mut stream)? {
            assert_ne!(message.kind, MessageType::Ack);
            match self.decoder.apply(&message)? {
                Update::Frame(frame) => frames.push((frame.id, frame.scene.ops.len())),
                Update::Control(control) => controls.push(control),
                _ => {}
            }
        }
        Ok((frames, controls))
    }

    fn show(&mut self, shot: Shot) -> Outcome<Told> {
        self.tell(Work {
            shot: Some(shot),
            ..Work::default()
        })
    }

    fn acknowledge(&mut self, frame: u32) -> Outcome<Vec<(u32, usize)>> {
        let work = Work {
            acknowledged: vec![(self.decoder.epoch(), frame)],
            ..Work::default()
        };
        Ok(self.tell(work)?.0)
    }
}

#[test]
fn only_a_few_frames_are_on_their_way() -> Outcome {
    let mut link = Link::new()?;
    for frame in 1..=MAX_UNACKNOWLEDGED as u32 {
        assert!(link.teller.is_ready());
        assert_eq!(link.show(shot(3, frame as u8))?.0, [(frame, 3)]);
    }
    assert!(!link.teller.is_ready());
    link.acknowledge(1)?;
    assert!(link.teller.is_ready());
    Ok(())
}

#[test]
fn a_client_that_lost_its_state_gets_the_last_picture_again() -> Outcome {
    let mut link = Link::new()?;
    link.show(shot(3, 1))?;
    link.show(shot(4, 2))?;
    let start_over = |link: &mut Link, viewport| -> Outcome<Work> {
        Ok(Work {
            restart: Some(Restart {
                epoch: link.decoder.begin(viewport)?,
                viewport,
            }),
            ..Work::default()
        })
    };
    let work = start_over(&mut link, VIEWPORT)?;
    assert_eq!(link.tell(work)?.0, [(1, 4)]);
    // For another size there is nothing to repeat.
    let turned = Viewport {
        width: 160,
        height: 200,
        scale: 2.0,
    };
    let work = start_over(&mut link, turned)?;
    assert!(link.tell(work)?.0.is_empty());
    // A scene of the old size that was painted meanwhile is given up.
    assert!(link.show(shot(3, 1))?.0.is_empty());
    let work = start_over(&mut link, turned)?;
    assert!(link.tell(work)?.0.is_empty());
    Ok(())
}

#[test]
fn a_fling_that_changes_nothing_has_reached_the_edge() -> Outcome {
    let mut link = Link::new()?;
    let fling = |shade| Shot {
        after_fling: true,
        ..shot(3, shade)
    };
    assert!(link.show(fling(1))?.1.is_empty());
    assert_eq!(link.show(fling(1))?.1, [HostControl::ScrollEdge { win: 1 }]);
    assert!(link.show(shot(3, 1))?.1.is_empty());
    Ok(())
}

#[test]
fn a_scene_above_a_limit_loses_its_top_and_not_the_link() -> Outcome {
    let mut link = Link::new()?;
    // Every operation has a clip of its own: more than the wire's table has.
    let monster = |shade| shot(MAX_MASKS * 2, shade);
    let (frames, _) = link.show(monster(1))?;
    let [(1, shown)] = frames.as_slice() else {
        return Err(format!("{frames:?}").into());
    };
    assert!((1..=MAX_MASKS).contains(shown), "{shown}");
    // While older frames are on their way it waits for them first.
    assert!(link.show(monster(2))?.0.is_empty());
    assert_eq!(link.acknowledge(1)?.len(), 1);
    Ok(())
}

/// `error` says that the window has stopped, so nothing else may say it.
#[test]
fn what_is_too_long_is_told_short() -> Outcome {
    let long = "x".repeat(70_000);
    let mut link = Link::new()?;
    let mut told = |control: HostControl| -> Outcome<HostControl> {
        let mut work = Work::default();
        work.items.push_back(Item::Control(Box::new(control)));
        let (frames, controls) = link.tell(work)?;
        assert!(frames.is_empty());
        let [control] = controls.as_slice() else {
            return Err(format!("{} messages", controls.len()).into());
        };
        Ok(control.clone())
    };
    let notice = told(HostControl::OpenUrl { url: long.clone() })?;
    assert!(matches!(&notice, HostControl::Notify { body, .. } if body.contains("address")));
    let (tag, title, body) = ("7".to_owned(), "Built".to_owned(), long.clone());
    let notice = told(HostControl::Notify { tag, title, body })?;
    assert!(matches!(
        &notice,
        HostControl::Notify { tag, title, body }
            if tag == "7" && title.starts_with("Built") && body.starts_with("xxx") && body.len() < 2000
    ));
    // It costs itself only.
    let text = "short".to_owned();
    let copy = HostControl::ClipboardWrite { text };
    assert_eq!(told(copy.clone())?, copy);
    let window = told(HostControl::Window {
        win: 1,
        title: long,
        main: true,
    })?;
    assert!(matches!(
        window,
        HostControl::Window {
            win: 1,
            main: true,
            ..
        }
    ));
    Ok(())
}
