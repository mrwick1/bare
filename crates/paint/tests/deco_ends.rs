//! The pixel at the end of an underline. The line covers a part of it, and Skia cuts where it rounds the color.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The color of the first pixel of an underline that starts a quarter of a pixel into it, on white.
fn start(thick: u32) -> u32 {
    let mut doc = bare_html::tree::parse(&format!(
        "<!doctype html><body style='margin:0;font:20px/30px sans-serif'><u style='margin-left:10.25px;color:#0000ee;text-decoration-thickness:{thick}px'>&nbsp;&nbsp;&nbsp;&nbsp;</u>"
    ));
    let mut rules = RuleSet::new((60.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 40);
    let y = (0..40).find(|&y| c.pixel(20, y) & 0xff_ffff == 0xee).expect("a line");
    c.pixel(10, y) & 0xff_ffff
}

#[test]
fn the_end_of_an_underline_has_the_color_of_skia() {
    // 192 of 256 parts of the color. A line of one row has 191.
    assert_eq!(start(2), 0x3f_3ff2);
    assert_eq!(start(1), 0x40_40f2);
}
