//! `fill-rule="evenodd"` on an inline `<svg>` shape leaves a hole where two contours overlap. Before, every fill used the nonzero rule,
//! so a square with an inner square that turns the same way was filled solid.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The red channel at the center of a 40px square, with a 10px band of the outer contour at its left edge, drawn black on white.
fn grey(inner: &str) -> (u32, u32) {
    let html = format!("<style>body {{ margin: 0 }}</style><svg width=40 height=40 viewBox='0 0 10 10' style='display:block'>{inner}</svg>");
    let mut doc = tree::parse(&html);
    let viewport = (60.0, 60.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let c = capture(&doc, &styles, &layout, 60, 60);
    (c.pixel(20, 20) >> 16 & 0xff, c.pixel(4, 20) >> 16 & 0xff)
}

const RING: &str = "M0 0H10V10H0ZM3 3H7V7H3Z";

#[test]
fn nonzero_fills_the_inner_contour() {
    assert_eq!(grey(&format!("<path d='{RING}'/>")), (0, 0));
    assert_eq!(grey(&format!("<path fill-rule='nonzero' d='{RING}'/>")), (0, 0));
}

#[test]
fn evenodd_attribute_leaves_a_hole() {
    assert_eq!(grey(&format!("<path fill-rule='evenodd' d='{RING}'/>")), (255, 0));
}

#[test]
fn evenodd_in_the_style_attribute_and_from_a_group() {
    assert_eq!(grey(&format!("<path style='fill-rule:evenodd' d='{RING}'/>")), (255, 0));
    assert_eq!(grey(&format!("<g fill-rule='evenodd'><path d='{RING}'/></g>")), (255, 0));
    assert_eq!(grey(&format!("<g fill-rule='evenodd'><path fill-rule='nonzero' d='{RING}'/></g>")), (0, 0));
}
