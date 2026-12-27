//! The marker inside a list item counts in the widths of its content: the numbers of Chrome 159, with a font of the same widths.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The width and the height of the first `tag`.
fn size(html: &str, tag: &str) -> (f32, f32) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;font:16px/24px sans-serif'>{html}"));
    let mut rules = RuleSet::new((600.0, 200.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (600.0, 200.0));
    let f = layout.fragments.iter().find(|f| doc.is_html(f.node, tag)).expect("a box");
    (f.rect.w, f.rect.h)
}

#[test]
fn a_box_as_wide_as_its_content_has_room_for_the_marker() {
    let text = size("<b style='float:left;font-weight:400'>More text</b>", "b").0;
    // 10.546875 for the triangle and 6.390625 after it.
    assert_eq!(size("<details style='float:left'><summary>More text</summary></details>", "summary"), (text + 16.9375, 24.0));
    // -1 before a disc of 6 + 2, and 16 after it.
    assert_eq!(size("<ul style='float:left;list-style-position:inside;padding:0'><li>More text</ul>", "li"), (text + 23.0, 24.0));
}

#[test]
fn a_line_breaks_after_the_marker_only_when_the_text_wraps() {
    let word = size("<b style='float:left;font-weight:400'>text</b>", "b").0;
    let narrow = |css: &str| size(&format!("<ul style='width:min-content;list-style-position:inside;padding:0;{css}'><li>text</ul>"), "li");
    assert_eq!(narrow(""), (word, 48.0));
    assert_eq!(narrow("white-space:nowrap"), (word + 23.0, 24.0));
}
