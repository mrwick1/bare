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

/// The green of a red shadow on white at `(x, y)`: 255 is no shadow.
fn green(c: &bare_paint::canvas::Canvas, x: u32, y: u32) -> i32 {
    (c.pixel(x, y) >> 8 & 0xff) as i32
}

#[test]
fn a_blur_is_the_gaussian() {
    // blur 10: the deviation is 5. Half of the strength at the edge, 16% one deviation out, 2% two out.
    let c = one("box-shadow: 0 0 10px red");
    for (x, want) in [(19, 137), (15, 209), (14, 219), (9, 250), (4, 255)] {
        assert!((green(&c, x, 40) - want).abs() <= 5, "x {x}: {} not {want}", green(&c, x, 40));
    }
    // No steps: each pixel is a little fainter than the one before.
    let row: Vec<i32> = (8..20).map(|x| green(&c, x, 40)).collect();
    assert!(row.windows(2).all(|w| w[0] > w[1]), "{row:?}");
    // The four sides are the same.
    assert_eq!(green(&c, 15, 40), green(&c, 84, 40));
    assert_eq!(green(&c, 50, 15), green(&c, 50, 64));
    // A square corner has a quarter of the strength.
    assert!((green(&c, 19, 19) - 196).abs() <= 6, "{}", green(&c, 19, 19));
}

#[test]
fn a_round_corner_has_less_blur() {
    let square = one("box-shadow: 0 0 10px red");
    let round = one("border-radius: 16px; box-shadow: 0 0 10px red");
    assert!(green(&round, 18, 18) > green(&square, 18, 18) + 15);
    // Skia blurs a round box in another way than a square one, so the two are a little apart.
    assert!((green(&round, 50, 18) - green(&square, 50, 18)).abs() <= 5, "far from the corners little changes");
    // The four corners are the same.
    let corners = [(18, 18), (81, 18), (18, 61), (81, 61)].map(|(x, y)| green(&round, x, y));
    assert!(corners.iter().all(|c| (c - corners[0]).abs() <= 1), "{corners:?}");
}

#[test]
fn an_inset_blur_fades_to_the_middle() {
    let c = one("box-shadow: inset 0 0 10px red");
    assert!((green(&c, 20, 40) - 137).abs() <= 6, "{}", green(&c, 20, 40));
    let row: Vec<i32> = (20..34).map(|x| green(&c, x, 40)).collect();
    assert!(row.windows(2).all(|w| w[0] <= w[1]) && row[13] > 250, "{row:?}");
    assert_eq!(c.pixel(18, 40), WHITE, "nothing outside");
}
