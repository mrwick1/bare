//! A positioned `::before` paints before the positioned children of its element, and a positioned `::after` paints after them
//! (CSS 2.1, Appendix E: tree order).

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;

/// The color at (30, 30).
fn at(html: &str) -> u32 {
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
    bare_paint::capture(&doc, &styles, &layout, 200, 100).pixel(30, 30)
}

fn page(css: &str) -> String {
    format!(
        "<style>body{{margin:0}}main{{position:absolute;inset:0}}p,.a::after,.b::before{{position:absolute;inset:0;margin:0;content:''}}\
         p{{background:#0f0}}.a::after,.b::before{{background:#f00}}{css}</style>"
    )
}

const RED: u32 = 0xffff_0000;
const GREEN: u32 = 0xff00_ff00;

#[test]
fn an_absolute_after_box_paints_over_the_absolute_children() {
    assert_eq!(at(&(page("") + "<main class=a><p></p></main>")), RED);
    assert_eq!(at(&(page("p,.a::after{z-index:1}") + "<main class=a><p></p></main>")), RED);
    assert_eq!(at(&(page("main{z-index:-10}") + "<main class=a><p></p></main>")), RED);
}

#[test]
fn an_absolute_before_box_paints_under_the_absolute_children() {
    assert_eq!(at(&(page("") + "<main class=b><p></p></main>")), GREEN);
}

/// The box of an earlier element stays under a later element.
#[test]
fn a_later_element_paints_over_an_after_box() {
    assert_eq!(at(&(page("main{position:static}") + "<main class=a></main><p></p>")), GREEN);
    assert_eq!(at(&(page("main{position:static}") + "<p></p><main class=b></main>")), RED);
}
