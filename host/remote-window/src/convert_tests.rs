//! One of each primitive, as GPUI hands them over.

use std::borrow::Cow;

use gpui::{
    AtlasKey, DevicePixels, Edges, MonochromeSprite, PathBuilder, PlatformAtlas, Point,
    RenderSvgParams, Size, checkerboard, linear_color_stop, linear_gradient, pattern_slash, point,
    px, rgba, size,
};
use yebisu_scene_wire::{FrameDecoder, FrameEncoder, HostControl, Notes, Update, read_message};

use super::*;

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

const CANVAS: Canvas = Canvas {
    window: 1,
    width: 400,
    height: 300,
    scale: 2.0,
};

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<ScaledPixels> {
    Bounds {
        origin: point(ScaledPixels(x), ScaledPixels(y)),
        size: size(ScaledPixels(w), ScaledPixels(h)),
    }
}

fn clip(x: f32, y: f32, w: f32, h: f32) -> ContentMask<ScaledPixels> {
    ContentMask {
        bounds: bounds(x, y, w, h),
    }
}

fn everything() -> ContentMask<ScaledPixels> {
    clip(0.0, 0.0, 400.0, 300.0)
}

fn all(value: f32) -> Corners<ScaledPixels> {
    Corners::all(ScaledPixels(value))
}

fn tile(atlas: &RemoteAtlas, name: &str, width: i32, height: i32) -> Outcome<AtlasTile> {
    let size = Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    };
    let key = AtlasKey::Svg(RenderSvgParams {
        path: name.to_owned().into(),
        size,
    });
    let bytes = vec![200; (width * height) as usize];
    let mut build = || Ok(Some((size, Cow::Borrowed(bytes.as_slice()))));
    Ok(atlas
        .get_or_insert_with(key, &mut build)?
        .ok_or("no tile")?)
}

fn converted(primitives: gpui::Scene, atlas: &RemoteAtlas) -> (Scene, bool) {
    let mut scene = primitives;
    scene.finish();
    Converter::default().convert(CANVAS, &scene, atlas)
}

/// The scene also has to pass the wire, there and back.
fn passes(scene: &Scene) -> Outcome<Scene> {
    let viewport = yebisu_scene_wire::Viewport {
        width: scene.width,
        height: scene.height,
        scale: scene.scale,
    };
    let mut decoder = FrameDecoder::new(viewport)?;
    let mut encoder = FrameEncoder::new(1, viewport)?;
    let window = HostControl::Window {
        win: scene.window,
        title: String::new(),
        main: true,
    };
    let mut bytes = window.to_bytes(1)?;
    let encoded = encoder.encode(scene, &Notes::default())?;
    let encoded = encoded.ok_or("nothing to send")?;
    assert_eq!(encoded.omitted, 0);
    bytes.extend(encoded.bytes);
    let mut stream = bytes.as_slice();
    let mut frame = None;
    while let Some(message) = read_message(&mut stream)? {
        if let Update::Frame(new) = decoder.apply(&message)? {
            frame = Some(new);
        }
    }
    Ok(Scene::clone(&frame.ok_or("no frame")?.scene))
}

#[test]
fn a_quad_with_every_background() -> Outcome {
    let quad = |background: gpui::Background| Quad {
        bounds: bounds(10.0, 20.0, 100.0, 50.0),
        content_mask: clip(0.0, 0.0, 60.5, 300.0),
        background,
        border_color: rgba(0x00ff_00ff).into(),
        corner_radii: all(7.5),
        border_widths: Edges {
            top: ScaledPixels(1.0),
            right: ScaledPixels(2.0),
            bottom: ScaledPixels(3.0),
            left: ScaledPixels(4.0),
        },
        border_style: BorderStyle::Dashed,
        ..Quad::default()
    };
    let red = rgba(0xff00_0080);
    let blue = Rgba::new(0, 0, 255, 255);
    let half_red = Rgba::new(255, 0, 0, 128);
    let gradient = linear_gradient(
        135.0,
        linear_color_stop(red, 0.25),
        linear_color_stop(rgba(0x0000_ffff), 1.0),
    );
    let cases = [
        (red.into(), Background::Solid(half_red)),
        (
            gradient.color_space(gpui::ColorSpace::Oklab),
            Background::Linear {
                oklab: true,
                angle: 135.0,
                stops: [
                    Stop {
                        color: half_red,
                        at: 0.25,
                    },
                    Stop {
                        color: blue,
                        at: 1.0,
                    },
                ],
            },
        ),
        (
            checkerboard(red, 8.0),
            Background::Checker {
                color: half_red,
                cell: 8.0,
            },
        ),
    ];
    for (given, expected) in cases {
        let mut scene = gpui::Scene::default();
        scene.insert_primitive(quad(given));
        let (scene, missing) = converted(scene, &RemoteAtlas::default());
        assert!(!missing);
        let fix = Fix::from_px;
        let op = Op {
            // Pixels are in when their centre is: 60.5 leaves the 61st out.
            clip: Area {
                x: 0,
                y: 0,
                w: 60,
                h: 300,
            },
            group: true,
            paint: Paint::Quad {
                rect: Rect::from_edges(10, 20, 110, 70),
                background: expected,
                border: Rgba::new(0, 255, 0, 255),
                radii: [fix(7.5); 4],
                widths: [1.0, 2.0, 3.0, 4.0].map(fix),
                dashed: true,
            },
        };
        assert_eq!(scene.ops, [op]);
        passes(&scene)?;
    }
    let mut scene = gpui::Scene::default();
    scene.insert_primitive(quad(pattern_slash(red, 2.0, 6.0)));
    let (scene, _) = converted(scene, &RemoteAtlas::default());
    let Some(Paint::Quad {
        background: Background::Slash {
            width, interval, ..
        },
        ..
    }) = scene.ops.first().map(|op| op.paint)
    else {
        return Err("no stripes".into());
    };
    assert!((width - 2.0).abs() < 0.02 && (interval - 6.0).abs() < 0.02);
    passes(&scene)?;
    Ok(())
}

#[test]
fn what_is_above_starts_a_new_group() {
    let quad = |x: f32| Quad {
        bounds: bounds(x, 0.0, 50.0, 50.0),
        content_mask: everything(),
        background: rgba(0xffff_ffff).into(),
        ..Quad::default()
    };
    let line = |x: f32| Underline {
        order: 0,
        pad: 0,
        bounds: bounds(x, 10.0, 40.0, 2.0),
        content_mask: everything(),
        color: rgba(0x0000_00ff).into(),
        thickness: ScaledPixels(2.0),
        wavy: false.into(),
    };
    let mut scene = gpui::Scene::default();
    scene.insert_primitive(quad(0.0));
    scene.insert_primitive(quad(60.0));
    scene.insert_primitive(line(0.0));
    scene.insert_primitive(quad(10.0));
    let (scene, _) = converted(scene, &RemoteAtlas::default());
    let groups: Vec<_> = scene.ops.iter().map(|op| op.group).collect();
    assert_eq!(groups, [true, false, true, true]);
}

#[test]
fn shadows_lines_icons() -> Outcome {
    let atlas = RemoteAtlas::default();
    let icon = tile(&atlas, "icon", 32, 32)?;
    let mut scene = gpui::Scene::default();
    scene.insert_primitive(Shadow {
        order: 0,
        blur_radius: ScaledPixels(6.0),
        bounds: bounds(100.0, 90.0, 80.0, 60.0),
        corner_radii: all(4.0),
        content_mask: everything(),
        color: rgba(0x0000_00ff).into(),
        shape_bounds: bounds(102.0, 94.0, 76.0, 52.0),
        shape_corner_radii: all(2.0),
        inset: true.into(),
        pad: 0,
    });
    scene.insert_primitive(Underline {
        order: 0,
        pad: 0,
        bounds: bounds(200.0, 10.0, 40.0, 6.0),
        content_mask: everything(),
        color: rgba(0xff00_00ff).into(),
        thickness: ScaledPixels(2.0),
        wavy: true.into(),
    });
    // A quarter turn about its middle, (308, 208).
    let turned = TransformationMatrix {
        rotation_scale: [[0.0, -1.0], [1.0, 0.0]],
        translation: [308.0 + 208.0, 208.0 - 308.0],
    };
    scene.insert_primitive(MonochromeSprite {
        order: 0,
        animation: gpui::SpriteAnimationId::NONE,
        tile: icon,
        bounds: bounds(300.0, 200.0, 16.0, 16.0),
        content_mask: everything(),
        color: rgba(0xffff_ffff).into(),
        transformation: turned,
    });
    let (scene, missing) = converted(scene, &atlas);
    assert!(!missing);
    let paints: Vec<_> = scene.ops.iter().map(|op| op.paint).collect();
    let [shadow, line, mask] = paints.as_slice() else {
        return Err("not three".into());
    };
    let fix = Fix::from_px;
    let expected = Paint::Shadow {
        shape: Rect::from_edges(102, 94, 178, 146),
        radii: [fix(2.0); 4],
        sigma: fix(6.0),
        color: Rgba::new(0, 0, 0, 255),
        inset: Some(Inset {
            rect: Rect::from_edges(100, 90, 180, 150),
            radii: [fix(4.0); 4],
        }),
    };
    assert_eq!(shadow, &expected);
    let expected = Paint::Line {
        x: 200,
        y: 10,
        width: 40,
        thickness: 2,
        color: Rgba::new(255, 0, 0, 255),
        wavy: true,
    };
    assert_eq!(line, &expected);
    let Paint::Mask {
        rect,
        matrix: Some(matrix),
        ..
    } = mask
    else {
        return Err("no matrix".into());
    };
    assert_eq!(*rect, Rect::from_edges(300, 200, 316, 216));
    let window = matrix.window_translation([300, 200]);
    assert_eq!(
        (matrix.linear, window),
        ([0.0, -1.0, 1.0, 0.0], [516.0, -100.0])
    );
    passes(&scene)?;
    Ok(())
}

#[test]
fn a_tile_that_is_gone_asks_for_a_new_picture() -> Outcome {
    let atlas = RemoteAtlas::default();
    let icon = tile(&atlas, "icon", 32, 32)?;
    let sprite = MonochromeSprite {
        order: 0,
        animation: gpui::SpriteAnimationId::NONE,
        tile: icon,
        bounds: bounds(0.0, 0.0, 16.0, 16.0),
        content_mask: everything(),
        color: rgba(0xffff_ffff).into(),
        transformation: TransformationMatrix::unit(),
    };
    atlas.remove_svg("icon");
    let mut scene = gpui::Scene::default();
    scene.insert_primitive(sprite);
    let (scene, missing) = converted(scene, &atlas);
    assert!(missing && scene.ops.is_empty());
    Ok(())
}

/// A path as `Window::paint_path` makes it.
fn path(x: f32, y: f32, zigzags: usize) -> Outcome<PaintedPath> {
    let mut builder = PathBuilder::fill();
    let at = |dx: f32, dy: f32| point(px(x + dx), px(y + dy));
    builder.move_to(at(0.0, 0.0));
    for step in 0..zigzags {
        let across = step as f32 / zigzags as f32 * 20.0;
        builder.line_to(at(across, if step % 2 == 0 { 0.0 } else { 2.0 }));
    }
    builder.line_to(at(20.0, 0.0));
    builder.curve_to(at(0.0, 0.0), at(10.0, 30.0));
    builder.close();
    let mask = ContentMask {
        bounds: Bounds {
            origin: Point::default(),
            size: size(px(200.0), px(150.0)),
        },
    };
    let color = rgba(0x3366_99ff).into();
    Ok(PaintedPath::new(builder.build()?, 2.0, mask, color))
}

#[test]
fn a_path_keeps_its_number_as_long_as_it_looks_the_same() -> Outcome {
    let atlas = RemoteAtlas::default();
    let mut converter = Converter::default();
    let mut shown = |x: f32, y: f32| -> Outcome<(u32, i32, i32, Arc<PathShape>)> {
        let mut scene = gpui::Scene::default();
        scene.insert_primitive(path(x, y, 0)?);
        scene.finish();
        let (scene, _) = converter.convert(CANVAS, &scene, &atlas);
        passes(&scene)?;
        let Some(Paint::Path { path, x, y, .. }) = scene.ops.first().map(|op| op.paint) else {
            return Err("no path".into());
        };
        let shape = scene.paths.get(&path).ok_or("no outline")?;
        Ok((path, x, y, shape.clone()))
    };
    let first = shown(10.0, 10.0)?;
    let moved = shown(15.0, 12.0)?;
    assert_eq!((first.1, first.2), (20, 20));
    assert_eq!((moved.1, moved.2), (30, 24));
    assert_eq!(first.0, moved.0);
    assert!(Arc::ptr_eq(&first.3, &moved.3));
    assert_eq!(first.3.contours().len(), 1);
    Ok(())
}

#[test]
fn a_path_above_the_limits_is_sent_as_pixels() -> Outcome {
    let atlas = RemoteAtlas::default();
    let mut scene = gpui::Scene::default();
    scene.insert_primitive(path(10.0, 10.0, 5000)?);
    let (scene, _) = converted(scene, &atlas);
    let Some(Paint::Mask { tile, color, .. }) = scene.ops.first().map(|op| op.paint) else {
        return Err("no mask".into());
    };
    assert_eq!(color, Rgba::new(0x33, 0x66, 0x99, 0xff));
    let tile = scene.tiles.get(&tile).ok_or("no tile")?;
    // The middle of the bow is covered, the corner below it is not.
    let at = |x: usize, y: usize| tile.bytes()[y * usize::from(tile.width()) + x];
    assert_eq!((at(20, 15), at(1, 28)), (255, 0));
    passes(&scene)?;

    // So are too many of them.
    let mut scene = gpui::Scene::default();
    for step in 0..MAX_SHAPES + 5 {
        let (x, y) = ((step % 20) as f32 * 9.7, (step / 20) as f32 * 8.3);
        let spread = step as f32 / 400.0;
        scene.insert_primitive(path(x + spread, y, 0)?);
    }
    let (scene, _) = converted(scene, &atlas);
    assert_eq!(scene.ops.len(), MAX_SHAPES + 5);
    assert!(scene.paths.len() <= MAX_SHAPES);
    passes(&scene)?;
    Ok(())
}
