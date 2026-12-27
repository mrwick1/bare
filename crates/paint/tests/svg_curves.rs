//! Curves and strokes of SVG shapes: the pixels are the ones that Chrome 159 draws.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The red parts of a row of pixels of an `<svg>` with `attrs` and `content`, at the top left corner of the page.
fn row(attrs: &str, content: &str, y: u32, n: u32) -> Vec<u32> {
    let mut doc = tree::parse(&format!("<!doctype html><style>body{{margin:0}}svg{{display:block}}</style><svg {attrs}>{content}</svg>"));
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
    (0..n).map(|x| c.pixel(x, y) >> 16 & 0xff).collect()
}

#[test]
fn an_arc_with_a_thin_stroke_is_a_hairline() {
    let at = |y| row("width=16 height=16 viewBox='0 0 24 24' fill=none stroke=black stroke-width=1.5 stroke-linecap=round", "<path d='M4 12a8 8 0 0 1 8 8'/>", y, 10);
    assert_eq!(at(8), [255, 255, 153, 69, 74, 157, 255, 255, 255, 255]);
    assert_eq!(at(10), [255, 255, 255, 255, 255, 255, 88, 158, 255, 255]);
    assert_eq!(at(13), [255, 255, 255, 255, 255, 255, 255, 156, 171, 255]);
}

#[test]
fn a_filled_icon_with_an_arc() {
    let at = |y| row("width=20 height=20 viewBox='0 0 16 16'", "<path d='M8 0a8 8 0 0 1 0 16V8H2.3Z'/>", y, 20);
    assert_eq!(at(2)[7..17], [253, 55, 0, 0, 0, 0, 0, 0, 12, 157]);
    assert_eq!(at(8)[2..], [255, 226, 13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 85]);
}

#[test]
fn a_chevron_with_round_caps_and_joins() {
    let at = |y| row("width=24 height=24 viewBox='0 0 24 24' fill=none stroke=black stroke-width=2 stroke-linecap=round stroke-linejoin=round", "<path d='m6 9 6 6 6-6'/>", y, 12);
    assert_eq!(at(9), [255, 255, 255, 255, 254, 48, 0, 35, 230, 255, 255, 255]);
    assert_eq!(at(12), [255, 255, 255, 255, 255, 255, 255, 232, 34, 0, 34, 232]);
    assert_eq!(at(14), [255, 255, 255, 255, 255, 255, 255, 255, 255, 230, 37, 0]);
}

#[test]
fn a_circle_with_a_stroke() {
    let at = |y| row("width=20 height=20", "<circle cx=10 cy=10 r=7 fill=none stroke=black stroke-width=3 />", y, 10);
    assert_eq!(at(3), [255, 255, 255, 255, 159, 12, 0, 0, 0, 0]);
    assert_eq!(at(10), [255, 151, 0, 0, 104, 255, 255, 255, 255, 255]);
    assert_eq!(at(17), [255, 255, 255, 255, 255, 239, 103, 16, 0, 0]);
}

#[test]
fn a_rect_between_pixels() {
    let at = |y| row("width=20 height=20", "<rect x=2.3 y=2.7 width=12.2 height=9.4 />", y, 15);
    assert_eq!(at(2)[1..4], [255, 202, 178]);
    assert_eq!(at(10)[1..4], [255, 76, 0]);
    assert_eq!(at(12)[1..4], [255, 237, 229]);
}
