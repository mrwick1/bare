//! `stroke-dasharray` and `stroke-dashoffset` from a style sheet cut the stroke of an inline `<svg>` shape. A checkbox of Material
//! hides its tick with a dash that starts after the end of the path. Before, the painter read the dash only from the attributes and the
//! `style` attribute, so an unchecked box showed the tick.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The number of dark pixels of a 24-unit tick drawn black in a 40px box, with the style sheet `css`.
fn dark(css: &str) -> usize {
    let html = format!(
        "<style>body {{ margin: 0 }} {css}</style><svg width=40 height=40 viewBox='0 0 24 24' style='display:block'><g><path fill=none stroke=black stroke-width=3 d='M1.73,12.91 8.1,19.28 22.79,4.59'/></g></svg>"
    );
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
    (0..40).flat_map(|y| (0..40).map(move |x| (x, y))).filter(|&(x, y)| c.pixel(x, y) >> 16 & 0xff < 128).count()
}

#[test]
fn a_dash_that_starts_past_the_end_hides_the_stroke() {
    assert!(dark("") > 50);
    assert_eq!(dark("path { stroke-dashoffset: 29.7833385; stroke-dasharray: 29.7833385 }"), 0);
}

#[test]
fn an_offset_of_zero_shows_the_whole_stroke() {
    assert_eq!(dark("path { stroke-dashoffset: 0; stroke-dasharray: 29.7833385px }"), dark(""));
}

#[test]
fn the_dash_of_a_group_rule_is_inherited() {
    assert_eq!(dark("g { stroke-dasharray: 29.79, 29.79; stroke-dashoffset: 29.79px }"), 0);
}

#[test]
fn a_list_of_dashes_cuts_the_stroke() {
    let (all, cut) = (dark(""), dark("path { stroke-dasharray: 3 3 }"));
    assert!(cut > all / 4 && cut < all * 3 / 4, "{cut} of {all}");
}
