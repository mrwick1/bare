//! Boxes with the same `z-index` paint in tree order (CSS 2.1, Appendix E, step 9). Layout puts the fragment of an absolute box
//! after the other fragments of its containing block, so the order of the fragments is not the order of the tree.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;

/// The color at (30, 30), and the tag of the element that the hit test finds there.
fn at(html: &str) -> (u32, String) {
    let mut doc = tree::parse(html);
    let viewport = (200.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    bare_css::generated::sync(&mut doc, &styles);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let hit = bare_paint::hit::hit_test(&doc, &styles, &layout, 30.0, 30.0).map_or_else(String::new, |n| doc.element_name(n).to_string());
    (bare_paint::capture(&doc, &styles, &layout, 200, 100).pixel(30, 30), hit)
}

/// The page body of crates.io: `main::before` covers `main`, and the content after it has the same `z-index`.
#[test]
fn content_paints_over_an_earlier_absolute_box_with_the_same_z_index() {
    let page = |a: &str, b: &str| {
        format!(
            "<style>body{{margin:0}}main{{position:relative;height:60px}}main::before{{content:'';position:absolute;inset:0;background:#f00;z-index:{a}}}\
             p{{position:relative;margin:0;height:60px;background:#0f0;z-index:{b}}}</style><main><p></p></main>"
        )
    };
    assert_eq!(at(&page("1", "1")), (0xff00_ff00, "p".into()));
    assert_eq!(at(&page("-1", "-1")).0, 0xff00_ff00);
    // A larger number still wins over the order of the tree.
    assert_eq!(at(&page("2", "1")).0, 0xffff_0000);
}
