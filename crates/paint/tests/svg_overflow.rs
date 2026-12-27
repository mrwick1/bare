//! `overflow` of an `<svg>`: `hidden` in the sheet of the browser, and `visible` draws outside the box, as in Chrome 159.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The first and the last column with a dark pixel in the middle row of a black square from -5 to 15, in an `<svg>` of 10 by 10 at (20, 20).
fn dark(attrs: &str, css: &str) -> Option<(u32, u32)> {
    let mut doc = tree::parse(&format!("<!doctype html><style>body{{margin:0}}svg{{position:absolute;left:20px;top:20px;{css}}}</style><svg width=10 height=10 {attrs}><rect x=-5 y=-5 width=20 height=20 /></svg>"));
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
    assert!(bare_layout::scroll::areas(&doc, &styles, &layout).list.is_empty(), "an `<svg>` never scrolls");
    let c = capture(&doc, &styles, &layout, 60, 60);
    let on: Vec<u32> = (0..60).filter(|&x| c.pixel(x, 25) & 0xff < 128).collect();
    Some((*on.first()?, *on.last()?))
}

#[test]
fn the_drawing_ends_at_the_box() {
    assert_eq!(dark("", ""), Some((20, 29)));
    assert_eq!(dark("overflow=visible", "overflow:hidden"), Some((20, 29)));
}

#[test]
fn a_visible_overflow_is_drawn() {
    assert_eq!(dark("", "overflow:visible"), Some((15, 34)));
    assert_eq!(dark("overflow=visible", ""), Some((15, 34)));
}

#[test]
fn an_empty_box_shows_its_overflow() {
    assert_eq!(dark("", "overflow:visible;width:0;height:0"), Some((15, 34)));
    assert_eq!(dark("", "width:0;height:0"), None);
}
