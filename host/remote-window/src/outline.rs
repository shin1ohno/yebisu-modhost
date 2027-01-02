//! Finds a path's outline again. GPUI keeps a path as tiles that list the
//! monotone curves near them; the curves still meet in bit-equal points, so
//! joining end to start gives back closed contours.

use std::collections::{HashMap, HashSet, VecDeque, hash_map::Entry};

use gpui::{PathCurve, PathTile, Point};
use yebisu_scene_wire::{Contour, Segment};

/// Steps per pixel. A path that moved by whole pixels gives the same numbers,
/// although its own coordinates were rounded elsewhere.
const STEPS: f32 = 256.0;

type Bits = [u32; 2];
type CurveBits = [Bits; 4];

fn bits(point: Point<f32>) -> Bits {
    // -0 meets 0.
    [(point.x + 0.0).to_bits(), (point.y + 0.0).to_bits()]
}

/// A curve in the direction the outline runs.
struct Arrow {
    start: Bits,
    end: Bits,
    segment: Segment,
    from: [f32; 2],
}

/// The outline, relative to `origin`.
pub(crate) fn contours(curves: &[PathCurve], tiles: &[PathTile], origin: [f32; 2]) -> Vec<Contour> {
    let arrows: Vec<Arrow> = unique(curves, tiles)
        .into_iter()
        .map(|curve| arrow(curve, origin))
        .collect();
    let mut from: HashMap<Bits, VecDeque<usize>> = HashMap::new();
    for (index, arrow) in arrows.iter().enumerate() {
        from.entry(arrow.start).or_default().push_back(index);
    }
    let mut used = HashSet::new();
    let mut contours = Vec::new();
    for (first, arrow) in arrows.iter().enumerate() {
        if !used.insert(first) {
            continue;
        }
        let mut contour = Contour {
            start: arrow.from,
            segments: vec![arrow.segment],
        };
        let mut at = arrow.end;
        while at != arrow.start {
            let next = from.get_mut(&at).and_then(|starts| {
                while let Some(index) = starts.pop_front() {
                    if used.insert(index) {
                        return arrows.get(index);
                    }
                }
                None
            });
            // An end nothing follows is closed with a straight line.
            let Some(next) = next else {
                break;
            };
            contour.segments.push(next.segment);
            at = next.end;
        }
        contours.push(contour);
    }
    contours
}

fn arrow(curve: &PathCurve, origin: [f32; 2]) -> Arrow {
    let place = |point: Point<f32>| {
        let [x, y] = origin;
        [point.x - x, point.y - y].map(|value| (value * STEPS).round() / STEPS)
    };
    let (start, end) = if curve.sign < 0.0 {
        (curve.p1, curve.p0)
    } else {
        (curve.p0, curve.p1)
    };
    let to = place(end);
    let segment = if curve.a == Point::default() {
        Segment::Line { to }
    } else {
        let control = Point {
            x: curve.p0.x + curve.b.x / 2.0,
            y: curve.p0.y + curve.b.y / 2.0,
        };
        Segment::Curve {
            control: place(control),
            to,
        }
    };
    Arrow {
        start: bits(start),
        end: bits(end),
        segment,
        from: place(start),
    }
}

/// Every curve as often as the path has it: the most often one tile lists it.
/// Tiles outside the clip are gone, but their curves are still in the list.
fn unique<'a>(curves: &'a [PathCurve], tiles: &[PathTile]) -> Vec<&'a PathCurve> {
    let key = |curve: &PathCurve| -> (CurveBits, bool) {
        let points = [curve.p0, curve.p1, curve.a, curve.b].map(bits);
        (points, curve.sign < 0.0)
    };
    let mut found: HashMap<_, usize> = HashMap::new();
    let mut unique = Vec::new();
    let mut here: HashMap<_, usize> = HashMap::new();
    for tile in tiles {
        let start = tile.curve_start as usize;
        let listed = curves.get(start..start.saturating_add(tile.curve_count as usize));
        here.clear();
        for curve in listed.unwrap_or_default() {
            let key = key(curve);
            let count = here.entry(key).or_default();
            *count += 1;
            let known = found.entry(key).or_default();
            if *count > *known {
                *known = *count;
                unique.push(curve);
            }
        }
    }
    for curve in curves {
        if let Entry::Vacant(entry) = found.entry(key(curve)) {
            entry.insert(1);
            unique.push(curve);
        }
    }
    unique
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod tests;
