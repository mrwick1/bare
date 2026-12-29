//! `transform` that turns by any angle, scales or skews a box (a bilinear sample of the box): paint, hit test and extents.

use bare_css::cascade::{Origin, RuleSet, Source, Styles, UA_CSS};
use bare_html::dom::Document;
use bare_html::tree;
use bare_layout::fragment::Layout;
use bare_paint::canvas::Canvas;
use bare_paint::display::Item;
use bare_paint::{Painter, hit};

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const WHITE: u32 = 0xffff_ffff;

/// A channel of a pixel, 0 to 255: `shift` 16 red, 8 green, 0 blue.
fn ch(p: u32, shift: u32) -> i32 {
    ((p >> shift) & 255) as i32
}

fn near(p: u32, want: [i32; 3]) -> bool {
    [16, 8, 0].iter().zip(want).all(|(&s, w)| (ch(p, s) - w).abs() <= 3)
}

struct Page {
    doc: Document,
    styles: Styles,
    layout: Layout,
}

fn page(body: &str) -> Page {
    let html = format!("<style>body {{ margin: 0 }} .r {{ width: 50px; height: 50px; background: #f00 }}</style>{body}");
    let mut doc = tree::parse(&html);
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
    Page { doc, styles, layout }
}

impl Page {
    fn paint(&self) -> (Canvas<'static>, Painter) {
        let mut canvas = Canvas::new(300, 300);
        let mut painter = Painter::new();
        painter.paint(&self.doc, &self.styles, &self.layout, &mut canvas);
        (canvas, painter)
    }
}

fn at(c: &Canvas, x: usize, y: usize) -> u32 {
    c.pixels[y * 300 + x]
}

/// A 100 by 50 blue box at (50, 50) with a red left half. Its middle is (100, 75).
fn box_with(style: &str) -> String {
    format!("<div style='margin: 50px 0 0 50px; width: 100px; height: 50px; background: #00f; {style}'><div class=r></div></div>")
}

#[test]
fn a_scale_of_two_grows_the_box_about_its_middle() {
    let (c, _) = page(&box_with("transform: scale(2)")).paint();
    // The box is 200 wide and 100 high about (100, 75): x 0..200, y 25..125. The left half is red.
    assert_eq!(at(&c, 10, 75), RED);
    assert_eq!(at(&c, 90, 40), RED);
    assert_eq!(at(&c, 150, 75), BLUE);
    assert_eq!(at(&c, 195, 120), BLUE);
    assert_eq!(at(&c, 100, 20), WHITE);
    assert_eq!(at(&c, 100, 130), WHITE);
}

#[test]
fn a_scale_of_one_half_shrinks_the_box() {
    let (c, _) = page(&box_with("transform: scale(0.5)")).paint();
    // 50 wide and 25 high about (100, 75): x 75..125, y 62.5..87.5.
    assert_eq!(at(&c, 85, 75), RED);
    assert_eq!(at(&c, 115, 75), BLUE);
    assert_eq!(at(&c, 55, 75), WHITE);
    assert_eq!(at(&c, 100, 55), WHITE);
}

#[test]
fn an_angle_of_45_degrees_turns_the_box_about_its_middle() {
    let (c, _) = page(&box_with("transform: rotate(45deg)")).paint();
    // The middle of each half goes about 25 px from the middle along the long side.
    assert_eq!(at(&c, 82, 57), RED);
    assert_eq!(at(&c, 118, 93), BLUE);
    // The tip is outside the old box (y 50..100) and in the new one.
    assert_eq!(at(&c, 133, 108), BLUE);
    // A corner of the old box is outside the new one.
    assert_eq!(at(&c, 51, 51), WHITE);
    assert_eq!(at(&c, 148, 98), WHITE);
}

#[test]
fn the_edge_of_a_turned_box_is_smooth() {
    let (c, _) = page(&box_with("transform: rotate(30deg)")).paint();
    let mut between = 0;
    for y in 0..300 {
        for x in 0..300 {
            let p = at(&c, x, y);
            if p != WHITE && p != RED && p != BLUE && p >> 24 == 0xff {
                between += 1;
            }
        }
    }
    // The edge is about 300 px long: a pixel of it takes a part of the box and a part of the page.
    assert!(between > 100, "{between} pixels of the edge");
}

#[test]
fn a_half_clear_box_over_the_page_is_half_clear_after_the_turn() {
    let (c, _) = page("<div style='margin: 50px 0 0 50px; width: 100px; height: 50px; background: rgba(0, 0, 255, 0.5); transform: rotate(45deg)'></div>").paint();
    assert!(near(at(&c, 100, 75), [127, 127, 255]), "{:08x}", at(&c, 100, 75));
    assert!(near(at(&c, 120, 90), [127, 127, 255]));
    assert_eq!(at(&c, 51, 51), WHITE);
}

#[test]
fn what_is_under_a_half_clear_turned_box_shows() {
    let html = "<div style='position: absolute; left: 0; top: 0; width: 300px; height: 300px; background: #f00'></div><div style='position: absolute; left: 50px; top: 50px; width: 100px; height: 50px; background: rgba(0, 0, 255, 0.5); transform: rotate(45deg)'></div>";
    let (c, _) = page(html).paint();
    assert!(near(at(&c, 100, 75), [127, 0, 127]), "{:08x}", at(&c, 100, 75));
    assert_eq!(at(&c, 51, 51), RED);
}

#[test]
fn a_skew_moves_the_top_and_the_bottom_apart() {
    let (c, _) = page(&box_with("transform: skewX(45deg)")).paint();
    // The top row is x 25..125, the bottom row x 75..175.
    assert_eq!(at(&c, 30, 52), RED);
    assert_eq!(at(&c, 140, 52), WHITE);
    assert_eq!(at(&c, 160, 98), BLUE);
    assert_eq!(at(&c, 60, 98), WHITE);
}

#[test]
fn a_turn_inside_a_turn_draws_the_net_turn() {
    let html = "<div style='margin: 50px 0 0 50px; width: 100px; height: 50px; transform: rotate(45deg)'><div style='width: 100px; height: 50px; background: #00f; transform: rotate(-45deg)'><div class=r></div></div></div>";
    let (c, _) = page(html).paint();
    assert_eq!(at(&c, 75, 75), RED);
    assert_eq!(at(&c, 125, 75), BLUE);
    assert_eq!(at(&c, 52, 40), WHITE);
}

#[test]
fn text_and_a_clip_go_with_the_turn() {
    let (c, _) = page("<div style='margin: 100px 0 0 100px; width: 40px; height: 40px; background: #000; transform: rotate(30deg); overflow: hidden'><div style='width: 400px; height: 400px; background: #f00'></div></div>").paint();
    // The clip is the box: a red pixel far from the box is not there.
    assert_eq!(at(&c, 200, 200), WHITE);
    assert_eq!(at(&c, 120, 120), RED);
}

#[test]
fn a_matrix_that_cannot_be_undone_paints_nothing() {
    let (c, _) = page(&box_with("transform: scale(0)")).paint();
    assert_eq!(at(&c, 60, 60), WHITE);
}

#[test]
fn a_click_lands_on_the_warped_box() {
    let p = page(&format!("<div id=o style='position: relative'>{}</div>", box_with("transform: rotate(45deg)").replace("<div class=r>", "<div id=a class=r>")));
    let (doc, st, lay) = (&p.doc, &p.styles, &p.layout);
    let name = |x: f32, y: f32| hit::hit_test(doc, st, lay, x, y).map(|n| doc.attr(n, bare_html::dom::Atom::ID).unwrap_or(doc.element_name(n)).to_string());
    assert_eq!(name(82.0, 57.0).as_deref(), Some("a"));
    assert_eq!(name(133.0, 108.0).as_deref(), Some("div"));
    assert_ne!(name(51.0, 51.0).as_deref(), Some("div"));
    assert_ne!(name(148.0, 98.0).as_deref(), Some("div"));
}

#[test]
fn the_matrix_of_the_list_is_the_one_about_the_middle() {
    let (_, painter) = page(&box_with("transform: rotate(45deg)")).paint();
    assert!(painter.list.items.iter().any(|i| matches!(i, Item::PushTransform { .. })));
    let m = painter.list.mats[0].0;
    assert!((m[0] - 0.7071).abs() < 1e-3 && (m[1] - 0.7071).abs() < 1e-3, "{m:?}");
    // The middle (100, 75) stays where it is.
    let (x, y) = bare_css::transform::apply(m, 100.0, 75.0);
    assert!((x - 100.0).abs() < 1e-2 && (y - 75.0).abs() < 1e-2, "{x} {y}");
}
