//! The static position of a box out of the flow that comes right after a word, and the place of a box in the middle of the line. Chrome 159.

use crate::block::tests::rect;

#[test]
fn a_box_after_a_word_goes_to_the_next_line_with_the_word() {
    let css = "p { width:100px; margin:0 } i { position:absolute; width:5px; height:5px }";
    let word = rect("<body style='margin:0'><b id=x style='display:inline-block'>bbbbbbbb</b>", css, "x").w;
    let r = rect("<body style='margin:0'><p>aaaaaaaa bbbbbbbb<i id=x></i></p>", css, "x");
    assert_eq!(r.x, word);
    assert!(r.y > 10.0);
    // After a space, the box stays on the line of the space.
    assert_eq!(rect("<body style='margin:0'><p>aaaaaaaa <i id=x></i>bbbbbbbb</p>", css, "x").y, 0.0);
}

#[test]
fn the_middle_is_cut_to_a_whole_part_of_a_pixel() {
    let css = "body { margin:0; font:14px/20px sans-serif } b { display:inline-block; vertical-align:middle; width:9px }";
    let y = |h: f32| rect(&format!("<b id=x style='height:{h}px'></b>x"), css, "x").y;
    // 1/64 px taller does not move the top by half of it.
    assert_eq!((y(4.0) * 64.0).fract(), 0.0);
    assert_eq!((y(4.015625) * 64.0).fract(), 0.0);
}

#[test]
fn half_the_x_height_is_rounded() {
    // 17px of the built-in face: 583.2 parts, and half of it is 291.6 parts.
    assert_eq!(crate::font::Metrics::new(17.0, crate::font::Face::Sans).half_x_height() * 64.0, 292.0);
}
