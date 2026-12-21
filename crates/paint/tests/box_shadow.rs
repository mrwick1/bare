//! `box-shadow` (OFS-118): a ring of spread with no blur paints like a border. An outer shadow paints outside the border box, an
//! `inset` one inside the padding box. Pages draw the borders of fields and code slots this way.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

const W: u32 = 200;
const H: u32 = 100;

fn render(html: &str) -> bare_paint::canvas::Canvas<'static> {
    let mut doc = tree::parse(html);
    let viewport = (W as f32, H as f32);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    capture(&doc, &styles, &layout, W, H)
}

/// One box at (20, 20), 60 x 40, white page.
fn one(style: &str) -> bare_paint::canvas::Canvas<'static> {
    render(&format!("<style>body {{ margin: 0; background: #fff }} #b {{ position: absolute; left: 20px; top: 20px; width: 60px; height: 40px; {style} }}</style><div id=b></div>"))
}

const RED: u32 = 0xff_ff0000;
const WHITE: u32 = 0xff_ffffff;

#[test]
fn an_inset_ring_paints_inside_the_box() {
    let c = one("box-shadow: inset 0 0 0 4px red");
    assert_eq!(c.pixel(21, 40) | 0xff00_0000, RED, "left edge, inside");
    assert_eq!(c.pixel(23, 40) | 0xff00_0000, RED, "4 px wide");
    assert_eq!(c.pixel(25, 40), WHITE, "the middle stays clear");
    assert_eq!(c.pixel(18, 40), WHITE, "nothing outside");
    assert_eq!(c.pixel(50, 58) | 0xff00_0000, RED, "bottom edge");
}

#[test]
fn an_outer_ring_paints_outside_the_box() {
    let c = one("box-shadow: 0 0 0 4px red; background: #fff");
    assert_eq!(c.pixel(17, 40) | 0xff00_0000, RED, "left of the box");
    assert_eq!(c.pixel(15, 40), WHITE, "4 px wide only");
    assert_eq!(c.pixel(21, 40), WHITE, "not inside the box");
    assert_eq!(c.pixel(50, 62) | 0xff00_0000, RED, "below the box");
}

#[test]
fn an_offset_shadow_and_a_list() {
    // Tailwind writes a list: a transparent offset ring, then the ring itself.
    let c = one("box-shadow: 0 0 #0000, 0 0 0 2px rgb(255, 0, 0), 5px 5px 0 0 red");
    assert_eq!(c.pixel(19, 40) | 0xff00_0000, RED, "the 2 px ring");
    assert_eq!(c.pixel(82, 50) | 0xff00_0000, RED, "the offset shadow on the right");
    assert_eq!(c.pixel(81, 22) | 0xff00_0000, RED, "the ring at the top right corner");
    assert_eq!(c.pixel(84, 22), WHITE, "the offset shadow starts 5 px down");
}

#[test]
fn a_blurred_shadow_fades() {
    let c = one("box-shadow: 0 0 8px red");
    let r = |x| (c.pixel(x, 40) >> 8) & 0xff;
    // Green falls as red grows: far is white, near the box is redder.
    assert_eq!(r(5), 0xff, "far from the box: white");
    assert!(r(18) < r(14), "redder near the box: {} {}", r(18), r(14));
    assert_eq!(c.pixel(50, 40), WHITE, "the box itself has no background");
}

#[test]
fn currentcolor_and_none() {
    let c = one("color: rgb(255, 0, 0); box-shadow: inset 0 0 0 3px");
    assert_eq!(c.pixel(21, 40) | 0xff00_0000, RED, "no color: currentcolor");
    let n = one("box-shadow: none");
    assert_eq!(n.pixel(21, 40), WHITE);
}
