//! A box that a transform moves by a part of a pixel has soft edges. The numbers are from Chrome 159: the red channel of the pixels at an edge,
//! for a box of 60 by 30 at (10, 10) with `translate(.359px, .641px)`.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;
use bare_paint::canvas::Canvas;

fn draw(css: &str, inside: &str) -> Canvas<'static> {
    let mut doc = parse(&format!("<body style='margin:0'><div style='position:absolute;left:10px;top:10px;width:60px;height:30px;box-sizing:border-box;transform:translate(.359px,.641px);{css}'>{inside}</div>"));
    let mut rules = RuleSet::new((90.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (90.0, 60.0));
    bare_paint::capture(&doc, &styles, &layout, 90, 60)
}

fn red(c: &Canvas, at: [(u32, u32); 3]) -> [u32; 3] {
    at.map(|(x, y)| c.pixel(x, y) >> 16 & 255)
}

fn check(c: &Canvas, [left, right, top, bottom]: [[u32; 3]; 4]) {
    for (what, got, want) in [
        ("left", red(c, [(9, 25), (10, 25), (11, 25)]), left),
        ("right", red(c, [(69, 25), (70, 25), (71, 25)]), right),
        ("top", red(c, [(40, 9), (40, 10), (40, 11)]), top),
        ("bottom", red(c, [(40, 39), (40, 40), (40, 41)]), bottom),
    ] {
        assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2), "{what}: {got:?}, Chrome has {want:?}");
    }
}

#[test]
fn a_filled_box() {
    check(&draw("background:#000", ""), [[255, 91, 0], [0, 163, 255], [255, 163, 0], [0, 91, 255]]);
}

#[test]
fn a_border_of_one_pixel() {
    let c = draw("border:1px solid #000", "");
    assert!(red(&c, [(10, 25), (11, 25), (12, 25)]).iter().zip([90u32, 164, 255]).all(|(a, b)| a.abs_diff(b) <= 3));
    assert!(red(&c, [(40, 10), (40, 11), (40, 12)]).iter().zip([163u32, 91, 255]).all(|(a, b)| a.abs_diff(b) <= 3));
}

#[test]
fn round_corners() {
    let c = draw("background:#000;border-radius:10px", "");
    assert!(red(&c, [(9, 25), (10, 25), (11, 25)]).iter().zip([255u32, 91, 0]).all(|(a, b)| a.abs_diff(b) <= 4));
    assert!(red(&c, [(69, 25), (70, 25), (71, 25)]).iter().zip([0u32, 164, 255]).all(|(a, b)| a.abs_diff(b) <= 4));
}

#[test]
fn a_move_by_whole_pixels_has_sharp_edges() {
    let c = draw("background:#000;transform:translate(1px,2px)", "");
    assert_eq!(red(&c, [(10, 25), (11, 25), (70, 25)]), [255, 0, 0]);
    assert_eq!(red(&c, [(40, 11), (40, 12), (40, 41)]), [255, 0, 0]);
}

#[test]
fn a_box_after_it_is_sharp() {
    let c = draw("background:#000", "</div><div style='position:absolute;left:0;top:50px;width:5px;height:5px;background:#000'>");
    assert_eq!(red(&c, [(4, 50), (5, 50), (4, 49)]), [0, 255, 255]);
}
