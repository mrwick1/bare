//! The masks of letters against Chrome 159 (`--disable-lcd-text`, no hinting).

use crate::glyf::{Part, real_points};
use crate::glyphs::Glyphs;
use bare_layout::font::Face;

/// The ink of a black "o" of Noto Sans at 32 px in Chrome. One point of its inner contour is halfway between two control points, but it is
/// in the font file: `glyf` must find it.
#[rustfmt::skip]
const O: [[u8; 17]; 19] = [
    [0, 0, 0, 0, 0, 5, 42, 76, 117, 104, 72, 13, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 92, 238, 255, 255, 255, 255, 255, 243, 153, 19, 0, 0, 0],
    [0, 0, 10, 165, 255, 255, 255, 255, 255, 255, 255, 255, 255, 221, 45, 0, 0],
    [0, 0, 132, 255, 255, 250, 129, 66, 15, 48, 102, 222, 255, 255, 217, 11, 0],
    [0, 32, 249, 255, 238, 62, 0, 0, 0, 0, 0, 19, 190, 255, 255, 140, 0],
    [0, 170, 255, 255, 133, 0, 0, 0, 0, 0, 0, 0, 41, 255, 255, 232, 3],
    [1, 255, 255, 251, 28, 0, 0, 0, 0, 0, 0, 0, 0, 180, 255, 255, 74],
    [22, 255, 255, 208, 0, 0, 0, 0, 0, 0, 0, 0, 0, 115, 255, 255, 124],
    [42, 255, 255, 186, 0, 0, 0, 0, 0, 0, 0, 0, 0, 94, 255, 255, 140],
    [54, 255, 255, 171, 0, 0, 0, 0, 0, 0, 0, 0, 0, 77, 255, 255, 148],
    [35, 255, 255, 193, 0, 0, 0, 0, 0, 0, 0, 0, 0, 99, 255, 255, 120],
    [5, 255, 255, 221, 0, 0, 0, 0, 0, 0, 0, 0, 0, 127, 255, 255, 84],
    [0, 205, 255, 255, 36, 0, 0, 0, 0, 0, 0, 0, 0, 192, 255, 255, 48],
    [0, 121, 255, 255, 140, 0, 0, 0, 0, 0, 0, 0, 42, 255, 255, 213, 1],
    [0, 25, 238, 255, 239, 65, 0, 0, 0, 0, 0, 19, 190, 255, 255, 71, 0],
    [0, 0, 90, 255, 255, 251, 133, 66, 15, 46, 102, 219, 255, 255, 184, 0, 0],
    [0, 0, 0, 100, 246, 255, 255, 255, 255, 255, 255, 255, 255, 172, 18, 0, 0],
    [0, 0, 0, 0, 44, 158, 243, 255, 255, 255, 245, 199, 86, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 3, 31, 57, 31, 1, 0, 0, 0, 0, 0, 0],
];

#[test]
fn a_letter_has_the_pixels_of_chrome() {
    let mut g = Glyphs::new();
    let (face, id) = g.glyph(Face::Sans, 'o');
    g.color(0xff00_0000);
    let e = g.get(face, id, 32.0, 0);
    assert_eq!((e.w, e.h, e.left, e.top), (17, 19, 1, -18));
    assert_eq!(g.mask(e), O.concat());
}

/// White text gets more coverage than black text: the last step of the mask looks at the color.
#[test]
fn the_color_changes_the_mask() {
    let mut g = Glyphs::new();
    let (face, id) = g.glyph(Face::Sans, 'o');
    let mut sum = |color| {
        g.color(color);
        let e = g.get(face, id, 16.0, 0);
        g.mask(e).iter().map(|&a| a as u32).sum::<u32>()
    };
    let (black, white) = (sum(0xff00_0000), sum(0xffff_ffff));
    assert!(black < white, "{black} {white}");
}

#[test]
fn a_broken_font_file_gives_fewer_points() {
    let font = include_bytes!("../../../data/fonts/NotoSans-Regular-subset.ttf");
    let id = Glyphs::new().glyph(Face::Sans, 'é').1;
    let mut all = Vec::new();
    assert!(real_points(font, 0, id, 1.0, Part::default(), 0, &mut all).is_some());
    assert!(all.len() > 10, "a glyph of two parts: {all:?}");
    for len in (0..font.len()).step_by(97) {
        real_points(&font[..len], 0, id, 1.0, Part::default(), 0, &mut Vec::new());
    }
    assert!(real_points(font, 0, u16::MAX, 1.0, Part::default(), 0, &mut Vec::new()).is_none());
}
