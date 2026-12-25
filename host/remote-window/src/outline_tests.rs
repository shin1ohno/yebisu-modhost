//! Outlines found again are filled and compared with GPUI's own way of
//! painting its tiles.

use gpui::{
    Background, Bounds, ContentMask, PaintedPath, PathBuilder, Pixels, point, px, red, size,
};
use yebisu_scene_wire::Rect;

use super::*;
use crate::coverage;

type Outcome = Result<(), Box<dyn std::error::Error>>;

const SCALE: f32 = 2.0;
/// The window, in device pixels.
const SIDE: u32 = 400;

/// `fs_path_tile` of gpui-pre-wgpu's shaders.wgsl for one pixel. The estimate
/// is adapted from Slug by Eric Lengyel (MIT).
fn shaded(tile: &PathTile, curves: &[PathCurve], [cx, cy]: [f32; 2], even_odd: bool) -> f32 {
    let root = |a: f32, b: f32, c: f32, direction: f32| {
        let discriminant = (b * b - 4.0 * a * c).max(0.0);
        let denominator = b + direction * discriminant.sqrt();
        if denominator == 0.0 {
            0.0
        } else {
            (-2.0 * c / denominator).clamp(0.0, 1.0)
        }
    };
    let (mut wx, mut wy) = (tile.backdrop as f32, tile.backdrop as f32);
    let (mut kx, mut ky) = (0.0_f32, 0.0_f32);
    for c in curves {
        if c.p0.x.min(c.p1.x) >= cx + 0.5 {
            break;
        }
        if c.p0.y >= cy + 0.5 {
            continue;
        }
        let (min_x, max_x) = (c.p0.x.min(c.p1.x), c.p0.x.max(c.p1.x));
        if c.p0.y <= cy && cy < c.p1.y {
            if max_x <= cx - 0.5 {
                wx += c.sign;
            } else {
                let t = root(c.a.y, c.b.y, c.p0.y - cy, 1.0);
                let d = cx - ((c.a.x * t + c.b.x) * t + c.p0.x);
                wx += c.sign * (d + 0.5).clamp(0.0, 1.0);
                kx = kx.max((1.0 - 2.0 * d.abs()).clamp(0.0, 1.0));
            }
        }
        if min_x <= cx && cx < max_x {
            let direction = if c.p1.x > c.p0.x { 1.0 } else { -1.0 };
            if c.p1.y <= cy - 0.5 {
                wy -= c.sign * direction;
            } else {
                let t = root(c.a.x, c.b.x, c.p0.x - cx, direction);
                let d = cy - ((c.a.y * t + c.b.y) * t + c.p0.y);
                wy -= c.sign * direction * (d + 0.5).clamp(0.0, 1.0);
                ky = ky.max((1.0 - 2.0 * d.abs()).clamp(0.0, 1.0));
            }
        }
        for (end, step) in [(c.p0, c.sign), (c.p1, -c.sign)] {
            let above = |y: f32| f32::from(u8::from(end.y <= y));
            if end.x <= tile.reference.x {
                wx -= step * (above(cy) - above(tile.reference.y));
            }
            if end.y <= tile.reference.y && end.x <= cx {
                wy += step;
            }
        }
    }
    let along = (wx * kx + wy * ky).abs() / (kx + ky).max(1.0 / 65_536.0);
    let value = along.max(wx.abs().min(wy.abs()));
    if even_odd {
        1.0 - (1.0 - (value * 0.5).fract() * 2.0).abs()
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// The whole window as GPUI's shader paints the tiles.
fn painted(tiles: &[PathTile], curves: &[PathCurve], even_odd: bool) -> Vec<u8> {
    let mut bytes = vec![0; (SIDE * SIDE) as usize];
    for tile in tiles {
        let from = tile.curve_start as usize;
        let own = curves.get(from..from + tile.curve_count as usize);
        let edge = |edge: f32| (edge - 0.5).ceil().clamp(0.0, SIDE as f32) as u32;
        for y in edge(tile.top_left.y)..edge(tile.bottom_right.y) {
            for x in edge(tile.top_left.x)..edge(tile.bottom_right.x) {
                let at = [x as f32 + 0.5, y as f32 + 0.5];
                let value = shaded(tile, own.unwrap_or_default(), at, even_odd);
                bytes[(y * SIDE + x) as usize] = (value * 255.0).round() as u8;
            }
        }
    }
    bytes
}

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

/// Compares the picture of a path inside `mask` with GPUI's.
fn compare(name: &str, builder: PathBuilder, mask: Bounds<Pixels>) -> Result<usize, String> {
    let path = builder.build().map_err(|error| error.to_string())?;
    let mask = ContentMask { bounds: mask };
    let path = PaintedPath::new(path, SCALE, mask, Background::from(red()));
    let (mut paints, mut curves, mut tiles) = (Vec::new(), Vec::new(), Vec::new());
    path.append_to(&mut paints, &mut curves, &mut tiles);
    let paint = paints.first().ok_or("no paint")?;
    let even_odd = paint.even_odd.as_bool();
    let left = paint.bounds.origin.x.as_f32().floor();
    let top = paint.bounds.origin.y.as_f32().floor();
    let contours = contours(&curves, &tiles, [left, top]);
    let window = Rect {
        x: -(left as i32),
        y: -(top as i32),
        w: SIDE,
        h: SIDE,
    };
    let ours = coverage::mask(&contours, even_odd, window);
    let theirs = painted(&tiles, &curves, even_odd);
    let inside = |at: usize| {
        let (x, y) = (at as u32 % SIDE, at as u32 / SIDE);
        let clip = mask.bounds.scale(SCALE);
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let (left, top) = (clip.origin.x.as_f32(), clip.origin.y.as_f32());
        let (right, bottom) = (
            left + clip.size.width.as_f32(),
            top + clip.size.height.as_f32(),
        );
        x > left && x < right && y > top && y < bottom
    };
    let pairs = ours.iter().zip(&theirs).enumerate();
    let off = pairs.filter(|(at, (a, b))| inside(*at) && a.abs_diff(**b) > 100);
    let off = off.count();
    let covered = theirs.iter().filter(|byte| **byte > 0).count();
    // Thin corners are estimated differently; a wrong outline is far more.
    if off * 200 > covered {
        return Err(format!("{name}: {off} of {covered} pixels differ"));
    }
    Ok(contours.len())
}

fn window() -> Bounds<Pixels> {
    Bounds {
        origin: at(0.0, 0.0),
        size: size(px(200.0), px(200.0)),
    }
}

fn star(builder: &mut PathBuilder) {
    // Five lines that cross: the middle is wound twice.
    for step in 0..5 {
        let angle = std::f32::consts::TAU * (step * 2) as f32 / 5.0;
        let to = at(100.3 + 80.0 * angle.sin(), 100.7 - 80.0 * angle.cos());
        if step == 0 {
            builder.move_to(to);
        } else {
            builder.line_to(to);
        }
    }
    builder.close();
}

#[test]
fn filled_shapes_look_the_same() -> Outcome {
    let mut boxed = PathBuilder::fill();
    boxed.move_to(at(20.0, 20.0));
    for to in [at(90.0, 20.0), at(90.0, 70.5), at(20.0, 70.5)] {
        boxed.line_to(to);
    }
    boxed.close();
    assert_eq!(compare("box", boxed, window())?, 1);
    let mut wound = PathBuilder::fill();
    star(&mut wound);
    compare("star", wound, window())?;
    let mut curved = PathBuilder::fill();
    curved.move_to(at(50.3, 80.7));
    curved.curve_to(at(130.3, 30.7), at(50.3, 30.7));
    curved.cubic_bezier_to(at(170.0, 180.0), at(190.0, 20.0), at(120.0, 120.0));
    curved.arc_to(at(40.0, 40.0), px(0.0), true, false, at(60.0, 150.0));
    curved.close();
    compare("curves", curved, window())?;
    Ok(())
}

#[test]
fn strokes_and_dashes_look_the_same() -> Outcome {
    for width in [1.0, 2.5, 12.0] {
        let mut stroke = PathBuilder::stroke(px(width));
        stroke.move_to(at(20.3, 150.7));
        stroke.cubic_bezier_to(at(180.0, 50.0), at(60.0, 10.0), at(140.0, 190.0));
        compare("stroke", stroke, window())?;
    }
    let mut dashed = PathBuilder::stroke(px(3.0)).dash_array(&[px(9.0), px(4.0)]);
    dashed.move_to(at(50.3, 30.7));
    dashed.arc_to(at(60.0, 60.0), px(0.0), true, true, at(120.3, 90.7));
    let contours = compare("dashes", dashed, window())?;
    assert!(contours > 10, "{contours}");
    Ok(())
}

#[test]
fn many_random_shapes_look_the_same() -> Outcome {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |max: f32| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1_u32 << 24) as f32 * max
    };
    for round in 0..200 {
        let mut builder = if round % 3 == 0 {
            PathBuilder::stroke(px(0.5 + next(8.0)))
        } else {
            PathBuilder::fill()
        };
        for _ in 0..=(round % 3) {
            builder.move_to(at(next(200.0), next(200.0)));
            for _ in 0..3 + round % 5 {
                let to = at(next(200.0), next(200.0));
                if next(1.0) < 0.5 {
                    builder.line_to(to);
                } else {
                    builder.curve_to(to, at(next(200.0), next(200.0)));
                }
            }
            builder.close();
        }
        // Tiles outside the clip are gone, but not the outline there.
        let clip = Bounds {
            origin: at(next(100.0), next(100.0)),
            size: size(px(20.0 + next(150.0)), px(20.0 + next(150.0))),
        };
        compare(&format!("shape {round}"), builder, clip)?;
    }
    Ok(())
}

#[test]
fn a_path_that_moved_by_whole_pixels_is_the_same_outline() -> Outcome {
    let outline = |x: f32, y: f32| -> Result<Vec<Contour>, Box<dyn std::error::Error>> {
        let mut builder = PathBuilder::stroke(px(1.5));
        builder.move_to(at(10.3 + x, 10.7 + y));
        builder.cubic_bezier_to(
            at(90.1 + x, 40.2 + y),
            at(30.3 + x, 90.4 + y),
            at(60.0 + x, y),
        );
        let everything = Bounds {
            origin: at(-1e4, -1e4),
            size: size(px(2e4), px(2e4)),
        };
        let mask = ContentMask { bounds: everything };
        let path = PaintedPath::new(builder.build()?, SCALE, mask, Background::from(red()));
        let (mut paints, mut curves, mut tiles) = (Vec::new(), Vec::new(), Vec::new());
        path.append_to(&mut paints, &mut curves, &mut tiles);
        let origin = paints.first().ok_or("no paint")?.bounds.origin;
        let origin = [origin.x.as_f32().floor(), origin.y.as_f32().floor()];
        Ok(contours(&curves, &tiles, origin))
    };
    let points = |contours: &[Contour]| -> Vec<[f32; 2]> {
        let mut points: Vec<_> = contours.iter().map(|contour| contour.start).collect();
        points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        points
    };
    let first = outline(0.0, 0.0)?;
    let moved = outline(40.0, 25.0)?;
    let near = |a: &[f32; 2], b: &[f32; 2]| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()) < 0.01;
    let (first, moved) = (points(&first), points(&moved));
    assert_eq!(first.len(), moved.len());
    assert!(first.iter().zip(&moved).all(|(a, b)| near(a, b)));
    Ok(())
}
