//! `text-overflow: ellipsis`: a line that is wider than the content box of a clipping block ends with "…".

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// The text of the display list of a page with one 100px wide box that holds `inner`.
fn shown(style: &str, inner: &str) -> String {
    let html = format!("<style>body {{ margin: 0 }} #b {{ width: 100px; font-size: 16px; {style} }}</style><div id=b>{inner}</div>");
    let mut doc = tree::parse(&html);
    let viewport = (200.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(200, 100);
    let mut painter = Painter::new();
    painter.paint(&doc, &styles, &layout, &mut canvas);
    painter.list.text.clone()
}

const LONG: &str = "The quick brown fox jumps over the lazy dog";

#[test]
fn a_long_nowrap_line_ends_with_an_ellipsis() {
    let text = shown("overflow: hidden; white-space: nowrap; text-overflow: ellipsis", LONG);
    assert!(text.ends_with('\u{2026}'), "{text:?}");
    assert!(text.starts_with("The quick"), "{text:?}");
    assert!(text.chars().count() < 20, "{text:?}");
}

#[test]
fn clip_and_a_visible_box_keep_the_whole_text() {
    for style in ["overflow: hidden; white-space: nowrap", "overflow: hidden; white-space: nowrap; text-overflow: clip", "white-space: nowrap; text-overflow: ellipsis"] {
        assert_eq!(shown(style, LONG), LONG, "{style}");
    }
}

#[test]
fn a_line_that_fits_has_no_ellipsis() {
    assert_eq!(shown("overflow: hidden; white-space: nowrap; text-overflow: ellipsis", "short"), "short");
}

#[test]
fn text_in_a_link_or_a_span_of_the_line_gets_the_ellipsis_too() {
    const CUT: &str = "overflow: hidden; white-space: nowrap; text-overflow: ellipsis";
    let direct = shown(CUT, LONG);
    assert_eq!(shown(CUT, &format!("<a>{LONG}</a>")), direct);
    assert_eq!(shown(CUT, &format!("<span><a>{LONG}</a></span> <b>more</b>")), direct);
    // The line of a block in the box is not a line of the box.
    assert_eq!(shown(CUT, &format!("<div>{LONG}</div>")), LONG);
}
