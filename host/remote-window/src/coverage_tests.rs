//! Fill rules and exact edges.

use super::*;

fn area(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

fn polygon(points: &[[f32; 2]]) -> Contour {
    let [start, rest @ ..] = points else {
        return Contour {
            start: [0.0; 2],
            segments: Vec::new(),
        };
    };
    Contour {
        start: *start,
        segments: rest.iter().map(|to| Segment::Line { to: *to }).collect(),
    }
}

fn square(from: f32, to: f32) -> Contour {
    polygon(&[[from, from], [to, from], [to, to], [from, to]])
}

#[test]
fn a_box_covers_parts_of_pixels() {
    let bytes = mask(&[square(1.5, 3.25)], false, area(0, 0, 5, 5));
    // The rest of a side in a pixel, times the same down.
    let part = [0.0, 0.5, 1.0, 0.25, 0.0];
    for (at, byte) in bytes.iter().enumerate() {
        let wanted: f32 = part[at % 5] * part[at / 5] * 255.0;
        assert!((f32::from(*byte) - wanted).abs() <= 1.0, "{at}: {byte}");
    }
    // The same through a window that starts elsewhere.
    let moved = mask(&[square(1.5, 3.25)], false, area(1, 2, 2, 2));
    let wanted = [bytes[11], bytes[12], bytes[16], bytes[17]];
    assert_eq!(moved, wanted);
}

#[test]
fn the_fill_rule_decides_about_the_middle() {
    let nested = [square(0.0, 9.0), square(3.0, 6.0)];
    let at = |bytes: &[u8]| bytes[4 * 9 + 4];
    assert_eq!(at(&mask(&nested, false, area(0, 0, 9, 9))), 255);
    assert_eq!(at(&mask(&nested, true, area(0, 0, 9, 9))), 0);
    // A hole that runs the other way is one under both rules.
    let hole = polygon(&[[3.0, 3.0], [3.0, 6.0], [6.0, 6.0], [6.0, 3.0]]);
    let ring = [square(0.0, 9.0), hole];
    assert_eq!(at(&mask(&ring, false, area(0, 0, 9, 9))), 0);
}

#[test]
fn a_curve_covers_its_area() {
    // A parabola over a base of 60, 30 high: two thirds of the box.
    let bow = Contour {
        start: [0.0, 40.0],
        segments: vec![Segment::Curve {
            control: [30.0, -20.0],
            to: [60.0, 40.0],
        }],
    };
    let bytes = mask(&[bow], false, area(0, 0, 60, 40));
    let sum: f32 = bytes.iter().map(|byte| f32::from(*byte) / 255.0).sum();
    assert!((sum - 60.0 * 30.0 * 2.0 / 3.0).abs() < 2.0, "{sum}");
}

#[test]
fn nothing_is_painted_from_nothing() {
    assert!(
        mask(&[], false, area(0, 0, 3, 3))
            .iter()
            .all(|byte| *byte == 0)
    );
    assert!(mask(&[square(0.0, 3.0)], false, area(0, 0, 0, 3)).is_empty());
    let far = mask(&[square(-9.0, -3.0)], false, area(0, 0, 3, 3));
    assert!(far.iter().all(|byte| *byte == 0));
}
