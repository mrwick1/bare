//! A box with paint containment, or one that a transform moves by a part of a pixel, stands on a whole pixel, and what it holds is drawn from there (measured in Chrome 159).

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The first row with the color of the inner box. The outer box starts at 10.4, and the inner one 0.4 lower.
fn top(style: &str) -> u32 {
    let mut doc = tree::parse(&format!(
        "<style>body {{ margin: 0 }} .o {{ position: absolute; top: 10.4px; width: 40px }} p {{ margin: 0; height: 20px; background: #00f }}</style>\
         <div class=o><div style='padding-top: .4px; {style}'><p></p></div></div>"
    ));
    let viewport = (100.0, 60.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let shot = capture(&doc, &styles, &layout, 100, 60);
    (0..60).find(|&y| shot.pixel(20, y) == 0xff00_00ff).expect("the blue box")
}

#[test]
fn paint_containment_drops_the_fraction_of_the_place() {
    assert_eq!(top(""), 11, "10.8 goes to 11");
    assert_eq!(top("contain: layout"), 11);
    assert_eq!(top("overflow: hidden"), 11);
    for style in ["contain: paint", "contain: content", "contain: strict; height: 30px", "content-visibility: auto"] {
        assert_eq!(top(style), 10, "{style}: 10 and 0.4 go to 10");
    }
}

#[test]
fn a_move_by_a_part_of_a_pixel_keeps_the_fraction_of_the_place() {
    assert_eq!(top("transform: translateY(2px)"), 13, "a whole move keeps the fraction: 12.8");
    // The first row is soft: `top` gives the first full one.
    assert_eq!(top("transform: translateY(.3px)"), 12, "10.8 goes to 11, then 11.3");
    assert_eq!(top("transform: translateY(.6px)"), 12, "11.6");
    assert_eq!(top("translate: 0 -.6px"), 11, "10.4");
}
