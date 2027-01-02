//! What is under a picture, for the finger, VoiceOver and the keyboard.

use gpui::{Bounds, FrameNote, Pixels, Point};
use yebisu_scene_wire::{Area, Kinds, Notes, Region, TextLine};

use crate::convert::Canvas;

/// Logical points to the device pixels whose centres are inside.
pub(crate) fn area(bounds: Bounds<Pixels>, canvas: Canvas) -> Area {
    let left = f32::from(bounds.origin.x);
    let top = f32::from(bounds.origin.y);
    let right = left + f32::from(bounds.size.width);
    let bottom = top + f32::from(bounds.size.height);
    let edges = [left, top, right, bottom].map(|edge| edge * canvas.scale);
    Area::snapped(edges, Area::window(canvas.width, canvas.height))
}

/// A caret is thinner than a pixel at times, but still somewhere.
pub(crate) fn caret(bounds: Bounds<Pixels>, canvas: Canvas) -> Area {
    let shown = area(bounds, canvas);
    if !shown.is_empty() {
        return shown;
    }
    let line = Bounds {
        size: gpui::size(gpui::px(1.0 / canvas.scale), bounds.size.height),
        ..bounds
    };
    area(line, canvas)
}

pub(crate) fn notes(notes: &[FrameNote], canvas: Canvas) -> Notes {
    let mut to = Notes::default();
    for note in notes {
        match note {
            FrameNote::Region { bounds, kinds } => to.regions.push(Region {
                area: area(*bounds, canvas),
                kinds: Kinds(u16::try_from(*kinds).unwrap_or_default()),
            }),
            FrameNote::Text { bounds, text } => to.lines.push(TextLine {
                area: area(*bounds, canvas),
                text: text.to_string(),
            }),
        }
    }
    to
}

/// Everything the elements at a place react to, also the ones below others.
pub(crate) fn kinds_at(notes: &Notes, at: Point<Pixels>, scale: f32) -> Kinds {
    let [x, y] = [at.x, at.y].map(|value| f32::from(value) * scale);
    let within = |value: f32, from: u16, size: u16| {
        let from = f32::from(from);
        value >= from && value < from + f32::from(size)
    };
    let regions = notes.regions.iter();
    regions
        .filter(|region| {
            let Area {
                x: left,
                y: top,
                w,
                h,
            } = region.area;
            within(x, left, w) && within(y, top, h)
        })
        .fold(Kinds::default(), |kinds, region| kinds | region.kinds)
}
