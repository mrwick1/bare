//! SVG: what `xlink:href` names, sizes with units, `preserveAspectRatio` and `<use>`.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The colors at `points` of a 40 x 20 `<svg>` with `attrs` and `content`.
fn colors(attrs: &str, content: &str, points: &[(u32, u32)]) -> Vec<u32> {
    let html = format!("<style>body {{ margin: 0 }}</style><svg width=40 height=20 {attrs} style='display:block'>{content}</svg>");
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
    points.iter().map(|&(x, y)| c.pixel(x, y) & 0xff_ffff).collect()
}

const WHITE: u32 = 0xff_ffff;
const RED: u32 = 0xff_0000;

#[test]
fn a_gradient_takes_its_stops_from_xlink_href() {
    for href in ["href", "xlink:href"] {
        let svg = format!("<linearGradient id=s><stop stop-color=red offset=0 /><stop stop-color=red offset=1 /></linearGradient><linearGradient id=g {href}='#s'/><rect width=40 height=20 fill='url(#g)'/>");
        assert_eq!(colors("", &svg, &[(20, 10)]), [RED], "{href}");
    }
}

#[test]
fn a_size_can_be_a_percent_and_the_ratio_can_go() {
    assert_eq!(colors("viewBox='0 0 10 10'", "<rect width='50%' height='100%' fill=red />", &[(5, 10), (12, 10), (25, 10)]), [WHITE, RED, WHITE]);
    assert_eq!(colors("viewBox='0 0 10 10' preserveAspectRatio=none", "<rect width=5 height=10 fill=red />", &[(5, 10), (19, 10), (21, 10)]), [RED, RED, WHITE]);
    assert_eq!(colors("viewBox='0 0 10 10' preserveAspectRatio='xMinYMin'", "<rect width=10 height=10 fill=red />", &[(5, 10), (21, 10)]), [RED, WHITE]);
}

#[test]
fn use_draws_a_symbol_at_its_place() {
    for href in ["href", "xlink:href"] {
        let svg = format!("<symbol id=a viewBox='0 0 10 10'><rect width=10 height=10 fill=red /></symbol><use {href}='#a' x=20 width=20 height=20 />");
        assert_eq!(colors("", &svg, &[(10, 10), (30, 10)]), [WHITE, RED], "{href}");
    }
}
