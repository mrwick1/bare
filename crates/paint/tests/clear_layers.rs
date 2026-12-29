//! A box with `opacity`, a mask, a filter or a turn is drawn once on clear pixels, and goes on the page with its own alpha. The colors are from
//! headless Chrome 159.

use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// The colors at x 20, y 10 and y 30 of a box of 40 px at the corner with this CSS, over `page`.
fn faded(page: &str, css: &str, inside: &str) -> [u32; 2] {
    let mut doc = tree::parse(&format!("<body><div id=o>{inside}</div>"));
    let viewport = (60.0, 60.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let sheet = format!("html {{ background: {page} }} body {{ margin: 0 }} #o {{ width: 40px; height: 40px; {css} }} #o div {{ height: 20px; background: #000 }}");
    rules.add(&mut doc, &sheet, Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(60, 60);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    assert!(canvas.pixels.iter().all(|p| p >> 24 == 255), "the page has no holes");
    [canvas.pixel(20, 10) & 0xff_ffff, canvas.pixel(20, 30) & 0xff_ffff]
}

#[test]
fn a_faded_box_with_more_than_one_thing_is_a_layer() {
    assert_eq!(faded("#fff", "opacity: .5", "<div></div><div></div>"), [0x7e_7e7e; 2]);
    assert_eq!(faded("#fff", "opacity: .25; background: #000", "<div></div>"), [0xbe_bebe; 2]);
    assert_eq!(faded("#fff", "opacity: .25; background: #c84", "<div style='background: #48c'></div>"), [0xcf_e0f2, 0xf2_e0cf]);
}

#[test]
fn a_fade_around_one_thing_is_in_its_color() {
    assert_eq!(faded("#fff", "opacity: .5", "<div></div>"), [0x7f_7f7f, 0xff_ffff]);
    assert_eq!(faded("#fff", "opacity: .5; background: #000", ""), [0x7f_7f7f; 2]);
    assert_eq!(faded("#fff", "opacity: .25; background: #c84", ""), [0xf2_e1d0; 2]);
}

#[test]
fn a_mask_takes_its_part_of_the_color() {
    let half = "-webkit-mask-image: linear-gradient(#0008, #0008)";
    assert_eq!(faded("#fff", &format!("background: #c84; {half}"), ""), [0xe4_c09b; 2]);
    assert_eq!(faded("#fff", &format!("background: #c848; {half}"), ""), [0xf0_ddc9; 2]);
}

#[test]
fn a_blend_mode_sees_the_page_behind_a_faded_or_turned_box() {
    let one = |css: &str| faded("#8bd", &format!("background: #c84; {css}"), "")[0];
    assert_eq!(one("mix-blend-mode: multiply"), 0x6d_643b);
    assert_eq!(one("mix-blend-mode: multiply; opacity: .5"), 0x7a_8f8b);
    assert_eq!(one("mix-blend-mode: screen; opacity: .5"), 0xb8_cde2);
    assert_eq!(one("mix-blend-mode: multiply; opacity: .5; transform: rotate(90deg)"), 0x7a_8f8b);
    assert_eq!(one("mix-blend-mode: screen; transform: rotate(90deg)"), 0xe7_dfe6);
}
