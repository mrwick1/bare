//! `opacity` of an SVG element that paints more than one shape: they fade as one picture. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree;

/// The pixel at (30, 30) of an `<svg>` of 60 by 60.
fn mid(inner: &str) -> u32 {
    let mut doc = tree::parse(&format!("<body style='margin:0'><svg width=60 height=60 style='display:block'>{inner}</svg>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    bare_paint::capture(&doc, &styles, &layout, 60, 60).pixel(30, 30) & 0xff_ffff
}

const TWO: &str = "<rect width=40 height=40 /><rect x=20 y=20 width=40 height=40 fill=red />";

#[test]
fn a_group_fades_as_one() {
    assert_eq!(mid(&format!("<g opacity=.6>{TWO}</g>")), 0xff6666);
    assert_eq!(mid(&format!("<g style='opacity:.6'>{TWO}</g>")), 0xff6666);
    assert_eq!(mid(&format!("<g opacity=0>{TWO}</g>")), 0xffffff);
}

#[test]
fn a_used_group_fades_as_one() {
    assert_eq!(mid(&format!("<defs><g id=q>{TWO}</g></defs><use href=#q opacity=.6 />")), 0xff6666);
}

#[test]
fn a_line_covers_its_fill() {
    assert_eq!(mid("<rect x=30 y=10 width=20 height=40 fill=lime stroke=red stroke-width=20 opacity=.6 />"), 0xff6666);
}
