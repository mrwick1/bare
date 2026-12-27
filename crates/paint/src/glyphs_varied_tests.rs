//! The points of a glyph that the axes of a font moved, against the numbers of FreeType (`TT_Process_Simple_Glyph`).
use super::*;
use ab_glyph::point;

/// 48 px at 2048 units for an em: 1.5 parts of 1/64 px for a font unit.
const K: f32 = 48.0 / 2048.0;

fn first(curve: OutlineCurve, varied: bool) -> (f32, f32) {
    let (p, _) = rounded(&[curve], (&[], 0), 0, K, varied)[0].points();
    (p[0].0 * 64.0, p[0].1 * 64.0)
}

#[test]
fn a_moved_point_is_rounded_to_a_part_of_a_font_unit_first() {
    let line = || OutlineCurve::Line(point(0.33, -0.33), point(100.0, 0.0));
    // 0.33 is 21/64 of a unit, that is 31.5, then 32 parts of 1/64 of 1/64 px: up to 1. At once it is 0.495: down to 0.
    assert_eq!(first(line(), true), (1.0, 0.0));
    assert_eq!(first(line(), false), (0.0, 0.0));
}

#[test]
fn the_middle_of_two_moved_points_is_the_middle_of_the_rounded_ones() {
    // The middle has a small error, as `ttf-parser` works it out.
    let mid = point(30.3 + 0.0001, 0.0);
    let curves = [OutlineCurve::Quad(point(0.0, 0.0), point(10.3, 0.0), mid), OutlineCurve::Quad(mid, point(50.3, 0.0), point(90.0, 9.0))];
    let segs = rounded(&curves, (&[], 0), 0, K, true);
    // 10.3 and 50.3 units are 15 and 75 parts: the middle is 45. The middle by itself is 45.45.
    assert_eq!(segs[0].points().0[2].0 * 64.0, 45.0);
    assert_eq!(segs[1].points().0[0].0 * 64.0, 45.0);
}
