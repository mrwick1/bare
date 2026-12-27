//! A box at a part of a pixel that a transform moves: the inside keeps that part. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

#[test]
fn a_moved_box_keeps_the_fraction_of_its_place() {
    let mut doc = parse("<!doctype html><body style='margin:0'><div style='position:absolute;left:10.5px;top:10.734px;width:60px;height:30.75px;background:#000;transform:translate(-3.25px,-5.875px)'></div>");
    let mut rules = RuleSet::new((90.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (90.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 90, 60);
    let red = |x, y| c.pixel(x, y) >> 16 & 255;
    // The box is 30 pixels high, not 31.
    assert_eq!([4, 5, 6, 34, 35, 36].map(|y| red(40, y)), [255, 31, 0, 0, 223, 255]);
    assert_eq!([6, 7, 8, 66, 67, 68].map(|x| red(x, 20)), [255, 191, 0, 0, 63, 255]);
}
