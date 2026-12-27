//! `box-shadow` with an offset and no blur: the shape inside goes out of the shape outside. It drew over the whole box, or on all sides.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The red pixels at `points`, for a box at (20, 20) of 60 x 40.
fn red(style: &str, points: &[(u32, u32)]) -> Vec<bool> {
    let html = format!("<style>body {{ margin: 0; background: #fff }} #b {{ position: absolute; left: 20px; top: 20px; width: 60px; height: 40px; box-shadow: {style} }}</style><div id=b></div>");
    let mut doc = tree::parse(&html);
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let c = capture(&doc, &styles, &layout, 100, 100);
    points.iter().map(|&(x, y)| c.pixel(x, y) & 0xff_ffff == 0xff_0000).collect()
}

/// Above the box, its first row, its middle, its last row, below it, and its left column.
const AT: [(u32, u32); 6] = [(50, 19), (50, 20), (50, 40), (50, 59), (50, 60), (20, 40)];

#[test]
fn an_offset_moves_the_shape_to_one_side() {
    for round in ["", "; border-radius: 6px"] {
        assert_eq!(red(&format!("inset 0 -1px 0 red{round}"), &AT), [false, false, false, true, false, false], "{round}");
        assert_eq!(red(&format!("inset 0 1px 0 red{round}"), &AT), [false, true, false, false, false, false], "{round}");
        assert_eq!(red(&format!("inset 1px 0 0 red{round}"), &AT), [false, false, false, false, false, true], "{round}");
        assert_eq!(red(&format!("0 1px 0 red{round}"), &AT), [false, false, false, false, true, false], "{round}");
    }
    assert_eq!(red("inset 0 0 0 1px red", &AT), [false, true, false, true, false, true]);
    assert_eq!(red("inset 0 -80px 0 red", &AT), [false, true, true, true, false, true]);
}
