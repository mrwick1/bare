//! A box that `transform: translate(...)` only moves makes a stacking context: it paints over the boxes in the flow after it, and a
//! click there hits it (CSS Transforms 1, section 3).

use bare_css::cascade::{Origin, RuleSet, Source, Styles, UA_CSS};
use bare_html::dom::{Atom, Document};
use bare_html::tree;
use bare_layout::fragment::Layout;
use bare_paint::canvas::Canvas;
use bare_paint::{Painter, hit};

const BLUE: u32 = 0xff00_00ff;
const RED: u32 = 0xffff_0000;

fn page(body: &str) -> (Document, Styles, Layout) {
    let mut doc = tree::parse(&format!("<style>body {{ margin: 0 }}</style>{body}"));
    let viewport = (300.0, 300.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    (doc, styles, layout)
}

/// A blue box at y 0..40, moved down to y 30..70, then a red box in the flow at y 40..90. They overlap at y 40..70.
const MOVED: &str = "<div id=moved style='height: 40px; background: #00f; transform: translateY(30px)'><input id=field style='width: 100px'></div><span id=row style='display: inline-flex; width: 300px; height: 50px; background: #f00'></span>";

#[test]
fn a_moved_box_paints_over_the_flow_after_it() {
    let (doc, styles, layout) = page(MOVED);
    let mut canvas = Canvas::new(300, 300);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    assert_eq!(canvas.pixels[60 * 300 + 250], BLUE);
    assert_eq!(canvas.pixels[80 * 300 + 250], RED);
}

#[test]
fn a_click_on_a_moved_box_hits_it_and_not_the_flow_after_it() {
    let (doc, styles, layout) = page(MOVED);
    let id = |x: f32, y: f32| hit::hit_test(&doc, &styles, &layout, x, y).and_then(|n| doc.attr(n, Atom::ID)).map(str::to_string);
    assert_eq!(id(250.0, 60.0).as_deref(), Some("moved"));
    assert_eq!(id(20.0, 42.0).as_deref(), Some("field"));
    assert_eq!(id(250.0, 80.0).as_deref(), Some("row"));
}
