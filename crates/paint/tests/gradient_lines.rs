//! Hard stops of linear gradients that go through the centers of pixels: the last bit of the numbers decides, as in Chrome 159.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The dark pixels of each row of a box of `w` by `h` at (`x`, `y`) with the background `css`.
fn rows(css: &str, (x, y): (i32, i32), (w, h): (i32, i32)) -> Vec<String> {
    let mut doc = tree::parse(&format!("<style>body {{ margin: 0 }} i {{ position: absolute; left: {x}px; top: {y}px; width: {w}px; height: {h}px; background: {css} }}</style><i></i>"));
    let viewport = (300.0, 300.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let shot = capture(&doc, &styles, &layout, 300, 300);
    (y..y + h).map(|y| (x..x + w).map(|x| if shot.pixel(x as u32, y as u32) & 0xff < 128 { '#' } else { '.' }).collect()).collect()
}

#[test]
fn a_hatch_is_one_pixel_wide() {
    let css = "repeating-linear-gradient(315deg, #000 0, #000 1px, #fff 0, #fff 50%) 0 0 / 10px 10px";
    for (y, row) in rows(css, (0, 0), (30, 30)).iter().enumerate() {
        for (x, c) in row.chars().enumerate() {
            assert_eq!(c == '#', (x + y) % 10 == 8, "{x} {y}");
        }
    }
}

#[test]
fn a_diagonal_stop_at_the_place_of_the_box() {
    // The box starts in the second raster tile of Chrome.
    let half = rows("linear-gradient(135deg, #000 50%, #fff 50%)", (0, 200), (10, 10));
    assert_eq!(half[0], "#########.");
    assert_eq!(half[9], "..........");
}
