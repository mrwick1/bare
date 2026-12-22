//! `opacity`, `fill-opacity` and `stroke-opacity` on the elements of an inline `<svg>` fade what they paint. Before, a shape painted at
//! full alpha, so a two-tone icon lost its light tone.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

fn render(svg: &str) -> bare_paint::canvas::Canvas<'static> {
    let html = format!("<style>body {{ margin: 0 }}</style>{svg}");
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
    capture(&doc, &styles, &layout, 60, 60)
}

/// The red channel at the center of a 40px square drawn black on white.
fn grey(inner: &str) -> u32 {
    let c = render(&format!("<svg width=40 height=40 viewBox='0 0 10 10' style='display:block'>{inner}</svg>"));
    c.pixel(20, 20) >> 16 & 0xff
}

fn near(v: u32, want: u32) -> bool {
    v.abs_diff(want) <= 3
}

#[test]
fn a_shape_without_opacity_is_black() {
    assert_eq!(grey("<path d='M0 0h10v10H0z'/>"), 0);
}

#[test]
fn the_opacity_attribute_fades_a_shape() {
    let v = grey("<path d='M0 0h10v10H0z' opacity='.2'/>");
    assert!(near(v, 204), "got {v}");
}

#[test]
fn opacity_in_the_style_attribute_fades_a_shape() {
    let v = grey("<path d='M0 0h10v10H0z' style='opacity:.2'/>");
    assert!(near(v, 204), "got {v}");
}

#[test]
fn fill_opacity_fades_the_fill_and_is_inherited() {
    let v = grey("<path d='M0 0h10v10H0z' fill-opacity='.2'/>");
    assert!(near(v, 204), "got {v}");
    let v = grey("<g style='fill-opacity:50%'><path d='M0 0h10v10H0z'/></g>");
    assert!(near(v, 128), "got {v}");
}

#[test]
fn group_opacity_and_stroke_opacity_multiply() {
    let v = grey("<g opacity='.5'><path d='M0 0h10v10H0z' fill='none' stroke='#000' stroke-width='20' stroke-opacity='.5'/></g>");
    assert!(near(v, 191), "got {v}");
}

#[test]
fn fill_opacity_does_not_fade_the_stroke() {
    let v = grey("<path d='M0 0h10v10H0z' fill='none' stroke='#000' stroke-width='20' fill-opacity='0'/>");
    assert_eq!(v, 0);
}
