use std::{error::Error, io::Cursor};

use yebisu_scene_wire::{Area, FrameDecoder, MessageType, Notes, Scene, TextLine, read_message};

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

const SIZE: Viewport = Viewport {
    width: 200,
    height: 100,
    scale: 2.0,
};

fn scene(viewport: Viewport) -> Scene {
    Scene {
        window: 3,
        width: viewport.width,
        height: viewport.height,
        scale: viewport.scale,
        ..Scene::default()
    }
}

/// Notes with this one line of text, so that pictures differ.
fn notes(line: &str) -> Notes {
    let mut notes = Notes::default();
    notes.lines.push(TextLine {
        text: line.to_owned(),
        area: Area::window(50, 20),
    });
    notes
}

fn messages(bytes: &[u8]) -> Test<Vec<RawMessage>> {
    let mut from = Cursor::new(bytes);
    let mut out = Vec::new();
    while let Some(message) = read_message(&mut from)? {
        out.push(message);
    }
    Ok(out)
}

fn window(title: &str) -> HostControl {
    HostControl::Window {
        win: 3,
        title: title.to_owned(),
        main: true,
    }
}

fn show(album: &Album, client: u64, bytes: &[u8]) -> Test {
    for message in messages(bytes)? {
        album.see(client, &message);
    }
    Ok(())
}

fn lines(picture: &Picture) -> Vec<&str> {
    let lines = picture.frame.notes.lines.iter();
    lines.map(|line| line.text.as_str()).collect()
}

#[test]
fn the_last_picture_can_be_shown_to_another_client() -> Test {
    let album = Album::default();
    album.open(1, 5, SIZE);
    let mut host = FrameEncoder::new(5, SIZE)?;
    host.set_main(3);
    show(&album, 1, &window("Herdr").to_bytes(5)?)?;
    let encoded = host.encode(&scene(SIZE), &notes("one"))?.ok_or("nothing")?;
    show(&album, 1, &encoded.bytes)?;
    let encoded = host.encode(&scene(SIZE), &notes("two"))?.ok_or("nothing")?;
    show(&album, 1, &encoded.bytes)?;
    let picture = album.last(SIZE).ok_or("no picture")?;
    assert_eq!(lines(&picture), ["two"]);

    let mut other = FrameDecoder::starting_at(9, SIZE)?;
    let mut got = Vec::new();
    for message in messages(&picture.to_bytes(9)?)? {
        got.push(other.apply(&message)?);
    }
    assert_eq!(got.first(), Some(&Update::Control(window("Herdr"))));
    let Some(Update::Frame(frame)) = got.last() else {
        return Err("no frame".into());
    };
    assert_eq!(*frame.scene, scene(SIZE));
    assert_eq!(frame.notes, picture.frame.notes);

    // For another size there is none.
    let small = Viewport { width: 100, ..SIZE };
    assert!(album.last(small).is_none());
    Ok(())
}

#[test]
fn it_follows_epochs_and_forgets_strangers() -> Test {
    let album = Album::default();
    album.open(1, 1, SIZE);
    show(&album, 1, &window("Herdr").to_bytes(1)?)?;
    let small = Viewport { width: 100, ..SIZE };
    album.begin(1, 4, Some(small));
    let mut host = FrameEncoder::new(4, small)?;
    host.set_main(3);
    let encoded = host.encode(&scene(small), &notes("a"))?.ok_or("nothing")?;
    // The client before is closed already.
    show(&album, 0, &encoded.bytes)?;
    assert!(album.last(small).is_none());
    show(&album, 1, &encoded.bytes)?;
    assert!(album.last(small).is_some());

    // What cannot be read ends the following, not the program.
    let broken = RawMessage {
        kind: MessageType::Frame,
        epoch: 4,
        body: vec![1, 2, 3],
    };
    album.see(1, &broken);
    assert!(album.last(small).is_some());
    Ok(())
}
