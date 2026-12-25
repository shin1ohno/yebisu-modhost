//! Paints an outline into a coverage mask: for clients that take no outlines,
//! and for outlines above the limits of the wire.

use yebisu_scene_wire::{Contour, Rect, Segment};

/// Sample lines per row of pixels; along a line coverage is exact.
const LINES: usize = 16;
/// How far a curve may be from the lines it becomes, in pixels.
const FLATNESS: f32 = 0.05;
const MAX_STEPS: f32 = 64.0;

/// A line that goes down; `up` tells that the outline runs the other way.
struct Edge {
    top: [f32; 2],
    bottom: [f32; 2],
    up: bool,
}

/// One byte per pixel of `area`, which is in the coordinates of the outline.
pub(crate) fn mask(contours: &[Contour], even_odd: bool, area: Rect) -> Vec<u8> {
    let (width, height) = (area.w as usize, area.h as usize);
    let (left, top) = (area.x as f32, area.y as f32);
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); height];
    let edges = edges(contours);
    for (index, edge) in edges.iter().enumerate() {
        let first = (edge.top[1] - top).floor().max(0.0) as usize;
        let last = (edge.bottom[1] - top).ceil().max(0.0) as usize;
        for row in rows.iter_mut().take(last).skip(first) {
            row.push(index);
        }
    }
    let mut bytes = Vec::with_capacity(width * height);
    let mut sums = vec![0.0_f32; width];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for (row, active) in rows.iter().enumerate() {
        sums.fill(0.0);
        for line in 0..LINES {
            let y = top + row as f32 + (line as f32 + 0.5) / LINES as f32;
            crossings.clear();
            crossings.extend(
                active
                    .iter()
                    .filter_map(|index| edges.get(*index)?.crossing(y))
                    .map(|(x, turn)| (x - left, turn)),
            );
            crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut winding = 0;
            for pair in crossings.windows(2) {
                let [(from, turn), (to, _)] = pair else {
                    continue;
                };
                winding += turn;
                let inside = if even_odd {
                    winding % 2 != 0
                } else {
                    winding != 0
                };
                if inside {
                    add_span(&mut sums, *from, *to);
                }
            }
        }
        let byte = |sum: &f32| (sum / LINES as f32 * 255.0).round() as u8;
        bytes.extend(sums.iter().map(byte));
    }
    bytes
}

/// Adds how much of each pixel lies between `from` and `to`.
fn add_span(sums: &mut [f32], from: f32, to: f32) {
    let (from, to) = (from.max(0.0), to.min(sums.len() as f32));
    if from >= to {
        return;
    }
    let (first, last) = (from.floor() as usize, to.ceil() as usize);
    let span = sums.iter_mut().enumerate().take(last).skip(first);
    for (index, sum) in span {
        let left = index as f32;
        *sum += to.min(left + 1.0) - from.max(left);
    }
}

fn edges(contours: &[Contour]) -> Vec<Edge> {
    let mut edges = Vec::new();
    for contour in contours {
        let mut at = contour.start;
        for segment in &contour.segments {
            match *segment {
                Segment::Line { to } => {
                    edges.extend(Edge::new(at, to));
                    at = to;
                }
                Segment::Curve { control, to } => {
                    let bend = [0, 1].map(|axis| at[axis] - 2.0 * control[axis] + to[axis]);
                    let steps = (bend[0].hypot(bend[1]) / (4.0 * FLATNESS)).sqrt();
                    let steps = steps.ceil().clamp(1.0, MAX_STEPS);
                    let start = at;
                    for step in 1..=steps as u32 {
                        let t = step as f32 / steps;
                        let u = 1.0 - t;
                        let next = [0, 1].map(|axis| {
                            u * u * start[axis] + 2.0 * u * t * control[axis] + t * t * to[axis]
                        });
                        edges.extend(Edge::new(at, next));
                        at = next;
                    }
                }
            }
        }
        edges.extend(Edge::new(at, contour.start));
    }
    edges
}

impl Edge {
    /// `None` for a level line: no sample line crosses it.
    fn new(from: [f32; 2], to: [f32; 2]) -> Option<Self> {
        let up = from[1] > to[1];
        let (top, bottom) = if up { (to, from) } else { (from, to) };
        (top[1] < bottom[1]).then_some(Self { top, bottom, up })
    }

    fn crossing(&self, y: f32) -> Option<(f32, i32)> {
        if y < self.top[1] || y >= self.bottom[1] {
            return None;
        }
        let along = (y - self.top[1]) / (self.bottom[1] - self.top[1]);
        let x = self.top[0] + along * (self.bottom[0] - self.top[0]);
        Some((x, if self.up { -1 } else { 1 }))
    }
}

#[cfg(test)]
#[path = "coverage_tests.rs"]
mod tests;
