//! Rings with round corners. The numbers are pixels of Chrome 159, black on white.

use crate::canvas::{IRect, Shape};
use crate::round::Round;

/// The first `n` pixels of the rows `rows` of a ring: what is left of the white.
fn ring(d: i32, radius: f32, width: i32, rows: std::ops::Range<i32>, n: usize) -> Vec<Vec<u8>> {
    let s = Shape::new(IRect { x0: 0, y0: 0, x1: d, y1: d }, [radius; 8]);
    let r = Round::new(&s, Some(&s.inset(width, width, width, width))).unwrap();
    rows.map(|y| (0..n as i32).map(|x| 255 - r.row(y)[r.col(x)]).collect()).collect()
}

#[test]
fn a_line_of_1_px_is_a_hairline() {
    assert_eq!(ring(13, 6.5, 1, 0..7, 7), [[255, 255, 255, 231, 108, 48, 64], [255, 255, 175, 24, 170, 207, 255], [255, 175, 81, 255, 255, 255, 255], [231, 24, 255, 255, 255, 255, 255], [108, 170, 255, 255, 255, 255, 255], [48, 207, 255, 255, 255, 255, 255], [64, 255, 255, 255, 255, 255, 255]]);
}

#[test]
fn a_card_with_a_line_of_1_px() {
    assert_eq!(ring(40, 8.0, 1, 0..5, 10), [[255, 255, 255, 255, 245, 125, 72, 24, 0, 0], [255, 255, 255, 163, 10, 144, 183, 231, 255, 255], [255, 255, 158, 83, 255, 255, 255, 255, 255, 255], [255, 163, 83, 255, 255, 255, 255, 255, 255, 255], [245, 10, 255, 255, 255, 255, 255, 255, 255, 255]]);
}

#[test]
fn a_wide_line_is_two_outlines() {
    assert_eq!(ring(32, 16.0, 2, 0..5, 17), [[255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 249, 175, 91, 48, 28, 8, 9], [255, 255, 255, 255, 255, 255, 255, 255, 238, 112, 11, 0, 0, 0, 0, 0, 0], [255, 255, 255, 255, 255, 255, 253, 144, 17, 0, 4, 66, 138, 197, 220, 247, 247], [255, 255, 255, 255, 255, 241, 66, 0, 5, 105, 233, 255, 255, 255, 255, 255, 255], [255, 255, 255, 255, 220, 35, 0, 44, 218, 255, 255, 255, 255, 255, 255, 255, 255]]);
}

#[test]
fn a_line_with_square_and_round_corners_meets_in_miters() {
    // `border-radius: 10px 0 0 0` with a border of 3 px: the square corners are whole.
    let s = Shape::new(IRect { x0: 0, y0: 0, x1: 40, y1: 40 }, [10.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let r = Round::new(&s, Some(&s.inset(3, 3, 3, 3))).unwrap();
    let at = |x: i32, y: i32| r.row(y)[r.col(x)];
    for (x, y) in [(39, 0), (37, 2), (39, 39), (37, 37), (0, 39), (2, 37), (0, 20), (20, 39)] {
        assert_eq!(at(x, y), 255, "{x} {y}");
    }
    for (x, y) in [(0, 0), (36, 3), (36, 36), (3, 36), (20, 20)] {
        assert_eq!(at(x, y), 0, "{x} {y}");
    }
}
