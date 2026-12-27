//! Which texts of a line stay before the "…" of `text-overflow: ellipsis`, and how the "…" looks. All results are from Chrome 159.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;
use bare_paint::display::{DisplayList, Item};

/// The display list of a page with one 100px wide box that holds `inner`.
fn shown(style: &str, inner: &str) -> DisplayList {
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
    painter.list
}

const CUT: &str = "overflow: hidden; white-space: nowrap; text-overflow: ellipsis";

#[test]
fn a_text_with_no_room_for_a_letter_gives_the_dots_to_the_text_before_it() {
    // "one two three" is 97px wide: no letter of the bold text fits, and the first text is cut for the "…".
    let list = shown(CUT, "one two three<b>WWWW</b>");
    assert!(list.text.starts_with("one two t"), "{:?}", list.text);
    assert!(list.text.ends_with('\u{2026}') && !list.text.contains('W'), "{:?}", list.text);
    assert_eq!(list.text.matches('\u{2026}').count(), 1);
}

#[test]
fn the_first_letter_of_a_line_always_stays() {
    assert_eq!(shown(&format!("{CUT}; width: 9px"), "Tiny").text, "T\u{2026}");
}

#[test]
fn the_dots_have_the_color_of_the_block() {
    let list = shown(&format!("{CUT}; color: #112233"), "<a style='color: #cc3333'>The quick brown fox jumps over</a>");
    let colors: Vec<_> = list.items.iter().filter_map(|i| if let Item::Text { color, .. } = i { Some(*color) } else { None }).collect();
    assert_eq!(colors.len(), 2, "{:?}", list.text);
    assert_ne!(colors[0], colors[1]);
}
