//! The lines the campaign's client sends, and what it reads.

use serde_json::json;
use yebisu_scene_wire::{
    Background, Button, Contour, Mods, Notes, Op, PathShape, Phase, Rgba, Scene, Segment, Tile,
    TileFormat,
};

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn control(line: &str) -> Result<ClientControl> {
    match read_line(line.as_bytes())? {
        Line::Controls(controls) => controls.into_iter().next().ok_or(crate::Error::Hello),
        _ => Err(crate::Error::Hello),
    }
}

#[test]
fn the_size_is_in_points() -> Outcome {
    let line = r#"{"t":"size","w":1194,"h":834,"s":2,"dark":true,"notes":true}"#;
    let expected = Line::Size {
        viewport: Viewport {
            width: 2388,
            height: 1668,
            scale: 2.0,
        },
        dark: Some(true),
        notes: Some(true),
    };
    assert_eq!(read_line(line.as_bytes())?, expected);
    for absurd in [r#"{"t":"size"}"#, r#"{"t":"size","w":1e30,"h":-5,"s":1e9}"#] {
        let Line::Size { viewport, .. } = read_line(absurd.as_bytes())? else {
            return Err("no size".into());
        };
        viewport.check()?;
    }
    Ok(())
}

#[test]
fn a_finger_and_a_pointer() -> Outcome {
    let press = ClientControl::Press {
        win: FRONT,
        x: 10.0,
        y: 20.5,
        button: Button::Left,
        clicks: 2,
        mods: Mods::default(),
    };
    assert_eq!(control(r#"{"t":"down","x":10,"y":20.5,"n":2}"#)?, press);
    let release = ClientControl::Release {
        win: 3,
        x: 0.0,
        y: 0.0,
        button: Button::Right,
        clicks: 1,
        mods: Mods::default(),
    };
    assert_eq!(control(r#"{"t":"up","win":3,"b":"right"}"#)?, release);
    let scroll = ClientControl::Scroll {
        win: FRONT,
        x: 1.0,
        y: 2.0,
        dx: 0.0,
        dy: -9.0,
        phase: Phase::Moved,
        mods: Mods::default(),
    };
    assert_eq!(control(r#"{"t":"scroll","x":1,"y":2,"dy":-9}"#)?, scroll);
    assert_eq!(
        control(r#"{"t":"leave"}"#)?,
        ClientControl::Leave { win: FRONT }
    );
    let finger = Finger {
        win: FRONT,
        id: 1,
        phase: FingerPhase::Down,
        x: 5.0,
        y: 6.0,
    };
    let line = br#"{"t":"touch","id":1,"p":"start","x":5,"y":6}"#;
    assert_eq!(read_line(line)?, Line::Finger(finger));
    Ok(())
}

#[test]
fn keys_text_and_the_wires_own_messages() -> Outcome {
    let line = br#"{"t":"key","key":"a","char":"A","mods":{"shift":true}}"#;
    let mods = Mods {
        shift: true,
        ..Mods::default()
    };
    let key = "a".to_owned();
    let expected = Line::Controls(vec![
        ClientControl::KeyDown {
            win: FRONT,
            key: key.clone(),
            text: Some("A".to_owned()),
            repeat: false,
            mods,
        },
        ClientControl::KeyUp {
            win: FRONT,
            key,
            mods,
        },
    ]);
    assert_eq!(read_line(line)?, expected);
    // A key of the tool's key row, which stays down while a finger does.
    let line = r#"{"t":"keydown","key":"right","mods":{"ctrl":true},"held":true}"#;
    let mods = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let key = "right".to_owned();
    let down = ClientControl::KeyDown {
        win: FRONT,
        key: key.clone(),
        text: None,
        repeat: true,
        mods,
    };
    assert_eq!(control(line)?, down);
    let win = FRONT;
    let up = ClientControl::KeyUp {
        win,
        key,
        mods: Mods::default(),
    };
    assert_eq!(control(r#"{"t":"keyup","key":"right","mods":{}}"#)?, up);
    let line = r#"{"t":"modifiers","mods":{"ctrl":true}}"#;
    assert_eq!(control(line)?, ClientControl::Modifiers { win, mods });
    let none = ClientControl::Modifiers {
        win,
        mods: Mods::default(),
    };
    assert_eq!(control(r#"{"t":"modifiers"}"#)?, none);
    let line = r#"{"t":"down","x":1,"y":2,"mods":{"ctrl":true}}"#;
    assert!(matches!(control(line)?, ClientControl::Press { mods: held, .. } if held == mods));
    let commit = ClientControl::Commit {
        win: FRONT,
        text: "漢字".to_owned(),
    };
    assert_eq!(control(r#"{"t":"text","s":"漢字"}"#)?, commit);
    assert_eq!(
        control(r#"{"t":"ping","n":7}"#)?,
        ClientControl::Ping { n: 7 }
    );
    let press = control(r#"{"t":"long_press","x":1,"y":2}"#)?;
    assert!(matches!(press, ClientControl::LongPress { win: FRONT, .. }));
    let picked = control(r#"{"t":"picked","id":1,"paths":["/a"]}"#)?;
    assert!(matches!(picked, ClientControl::Picked { id: 1, .. }));
    assert_eq!(control(r#"{"t":"wiggle"}"#)?, ClientControl::Unknown);
    Ok(())
}

#[test]
fn a_broken_line_is_an_error() {
    for line in [
        "",
        "{",
        "nonsense",
        r#"{"t":"down","x":"far"}"#,
        r#"{"t":"picked"}"#,
    ] {
        assert!(read_line(line.as_bytes()).is_err(), "{line}");
    }
    for line in ["[]", "7", "null", "{}"] {
        // Harmless, whatever it means.
        let _ = read_line(line.as_bytes());
    }
}

const VIEWPORT: Viewport = Viewport {
    width: 100,
    height: 80,
    scale: 2.0,
};

fn scene(window: u32, tile: u32) -> std::result::Result<Shot, yebisu_scene_wire::Error> {
    let clip = Area::window(100, 80);
    let rect = Rect {
        x: 4,
        y: 6,
        w: 2,
        h: 2,
    };
    let color = Rgba::new(255, 0, 0, 255);
    let line = |x, y| Segment::Line { to: [x, y] };
    let square = Contour {
        start: [0.0, 0.0],
        segments: vec![line(10.0, 0.0), line(10.0, 10.0), line(0.0, 10.0)],
    };
    let shape = PathShape::new(false, [0.0, 0.0, 10.0, 10.0], vec![square])?;
    let op = |paint| Op {
        clip,
        group: true,
        paint,
    };
    let scene = Scene {
        window,
        width: 100,
        height: 80,
        scale: 2.0,
        ops: vec![
            op(Paint::Mask {
                tile,
                rect,
                color,
                matrix: None,
            }),
            op(Paint::Path {
                path: 1,
                x: 95,
                y: 20,
                background: Background::Solid(color),
            }),
        ],
        tiles: [(
            tile,
            Tile::new(TileFormat::Coverage, 2, 2, [1, 2, 3, 4])?.into(),
        )]
        .into(),
        paths: [(1, shape.into())].into(),
    };
    Ok(Shot {
        scene: scene.into(),
        notes: Notes::default().into(),
        after_fling: false,
    })
}

fn lines(bytes: &[u8]) -> Result<Vec<Value>> {
    let lines = bytes.split(|byte| *byte == b'\n');
    let lines = lines.filter(|line| !line.is_empty());
    lines
        .map(|line| Ok(serde_json::from_slice(line)?))
        .collect()
}

fn open(lines: &mut Lines, win: u32) -> Result<()> {
    let window = HostControl::Window {
        win,
        title: String::new(),
        main: win == 1,
    };
    lines.control(&window, &mut Vec::new())
}

#[test]
fn a_frame_as_the_page_paints_it() -> Outcome {
    let mut protocol = Lines::new(VIEWPORT, true)?;
    open(&mut protocol, 1)?;
    open(&mut protocol, 2)?;
    let mut bytes = Vec::new();
    assert_eq!(protocol.frame(&scene(1, 7)?, &mut bytes)?, Sent::New);
    protocol.written()?;
    let made = lines(&bytes)?;
    let [frame, ime] = made.as_slice() else {
        return Err("not two lines".into());
    };
    assert_eq!(
        (&frame["f"], &frame["w"], &frame["s"]),
        (&json!(1), &json!(50.0), &json!(2.0))
    );
    // The outline as a mask, cut at the window's edge.
    let mask = MASK_BIT | 1;
    let red = "#ff0000ff";
    let clip = [0, 0, 100, 80];
    let expected = json!([
        ["m", 4, 6, 2, 2, clip, 1, red, 0],
        [
            "p",
            95,
            20,
            5,
            10,
            clip,
            mask,
            red,
            [95.0, 20.0, 10.0, 10.0]
        ],
    ]);
    assert_eq!(frame["ops"], expected);
    let full = STANDARD.encode([255; 50]);
    let tiles = json!([[1, "m", 2, 2, "AQIDBA=="], [mask, "m", 5, 10, full]]);
    assert_eq!(frame["tiles"], tiles);
    assert_eq!(ime, &json!({"t": "ime", "win": 1, "on": false}));

    // The same again says nothing; another window gets its own copy of a tile.
    bytes.clear();
    assert_eq!(protocol.frame(&scene(1, 9)?, &mut bytes)?, Sent::Same);
    assert!(bytes.is_empty());
    assert_eq!(protocol.frame(&scene(2, 7)?, &mut bytes)?, Sent::New);
    protocol.written()?;
    let made = lines(&bytes)?;
    let tiles = made.first().and_then(|frame| frame["tiles"].as_array());
    let first = tiles.and_then(|tiles| tiles.first());
    assert_eq!(first, Some(&json!([1, "m", 2, 2, "AQIDBA=="])));
    Ok(())
}

#[test]
fn messages_have_the_names_the_tools_know() -> Outcome {
    let mut protocol = Lines::new(VIEWPORT, false)?;
    let path = "/a".to_owned();
    let mut bytes = Vec::new();
    for control in [
        HostControl::OpenFile {
            path: path.clone(),
            reveal: false,
        },
        HostControl::OpenFile { path, reveal: true },
        HostControl::ClipboardWrite {
            text: "b".to_owned(),
        },
        HostControl::OpenUrl {
            url: "https://a".to_owned(),
        },
    ] {
        protocol.control(&control, &mut bytes)?;
    }
    let expected = [
        json!({"t": "open_path", "path": "/a"}),
        json!({"t": "reveal", "path": "/a"}),
        json!({"t": "clipboard", "text": "b"}),
        json!({"t": "open_url", "url": "https://a"}),
    ];
    assert_eq!(lines(&bytes)?, expected);
    Ok(())
}
