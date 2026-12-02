//! `transform` that turns or flips a box (quarter turns, half turn, `scaleX(-1)`, `scaleY(-1)`): paint, hit test and bounds.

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
fn a_quarter_turn_paints_the_red_half_on_top() {
    let (c, _) = page(&box_with("transform: rotate(90deg)")).paint();
    // The turned box is 50 wide and 100 high about the same middle: x 75..125, y 25..125.
    assert_eq!(at(&c, 100, 30), RED);
    assert_eq!(at(&c, 76, 74), RED);
    assert_eq!(at(&c, 100, 100), BLUE);
    assert_eq!(at(&c, 123, 124), BLUE);
    // Where the box was and is not now.
    assert_eq!(at(&c, 55, 75), WHITE);
    assert_eq!(at(&c, 145, 75), WHITE);
    assert_eq!(at(&c, 100, 130), WHITE);
}

#[test]
fn a_flip_mirrors_the_box() {
    let (c, _) = page(&box_with("transform: scaleX(-1)")).paint();
    assert_eq!(at(&c, 140, 60), RED);
    assert_eq!(at(&c, 60, 60), BLUE);
    let (c, _) = page(&box_with("transform: scale(1, -1)")).paint();
    assert_eq!(at(&c, 60, 90), RED);
    assert_eq!(at(&c, 140, 90), BLUE);
}

#[test]
fn a_half_turn_puts_the_red_half_on_the_right() {
    let (c, _) = page(&box_with("transform: rotate(180deg)")).paint();
    assert_eq!(at(&c, 140, 90), RED);
    assert_eq!(at(&c, 60, 60), BLUE);
}

#[test]
fn the_origin_moves_the_turn() {
    // About the top left corner (50, 50): the box goes to x 0..50, y 50..150, and the red half is at the top of it.
    let (c, _) = page(&box_with("transform: rotate(90deg); transform-origin: 0 0")).paint();
    assert_eq!(at(&c, 25, 60), RED);
    assert_eq!(at(&c, 25, 120), BLUE);
    assert_eq!(at(&c, 100, 60), WHITE);
}

#[test]
fn text_turns_with_its_box() {
    let body = "<div style='margin: 50px 0 0 50px; width: 100px; height: 20px; font: 16px/20px sans-serif; transform: rotate(90deg)'>MMMMMM</div>";
    let (c, _) = page(body).paint();
    let dark: Vec<(usize, usize)> = (0..300).flat_map(|y| (0..300).map(move |x| (x, y))).filter(|&(x, y)| at(&c, x, y) != WHITE).collect();
    assert!(!dark.is_empty());
    let (x0, x1) = (dark.iter().map(|p| p.0).min().unwrap(), dark.iter().map(|p| p.0).max().unwrap());
    let (y0, y1) = (dark.iter().map(|p| p.1).min().unwrap(), dark.iter().map(|p| p.1).max().unwrap());
    // The line was wide and flat. Now it is high and narrow, inside the turned box (x 90..110, y 10..110).
    assert!(y1 - y0 > 3 * (x1 - x0), "{x0}..{x1} {y0}..{y1}");
    assert!(x0 >= 90 && x1 < 110 && y0 >= 10 && y1 < 110, "{x0}..{x1} {y0}..{y1}");
}

#[test]
fn two_half_turns_are_no_turn() {
    let plain = page(&box_with("")).paint().0;
    let body = "<div style='margin: 50px 0 0 50px; width: 100px; height: 50px; background: #00f; transform: rotate(180deg)'><div style='width: 100px; height: 50px; transform: rotate(180deg)'><div class=r></div></div></div>";
    let twice = page(body).paint().0;
    assert!(plain.pixels == twice.pixels, "the pixels differ");
}

#[test]
fn the_box_is_cut_by_the_clip_around_it() {
    let body = "<div style='margin: 50px 0 0 50px; width: 40px; height: 40px; overflow: hidden'><div style='width: 100px; height: 50px; background: #00f; transform: rotate(90deg)'></div></div>";
    let (c, _) = page(body).paint();
    // The child is turned about its middle (100, 75): it covers x 75..125, y 25..125. The clip is x 50..90, y 50..90.
    assert_eq!(at(&c, 80, 60), BLUE);
    assert_eq!(at(&c, 100, 60), WHITE);
    assert_eq!(at(&c, 80, 95), WHITE);
}

#[test]
fn a_turned_box_with_opacity_mixes_with_the_page() {
    let (c, _) = page(&box_with("transform: rotate(90deg); opacity: 0.5")).paint();
    let p = at(&c, 100, 30);
    assert!(p != RED && p != WHITE && (p >> 16) & 0xff == 0xff, "{p:08x}");
}

#[test]
fn the_identity_and_a_plain_move_make_no_bitmap() {
    for style in ["transform: rotate(0deg)", "transform: scale(1)", "transform: translate(10px, 0)", "transform: translate(0, 0)", ""] {
        let p = page(&box_with(style));
        assert!(p.layout.turns.is_empty(), "{style}");
        let (_, painter) = p.paint();
        assert!(!painter.list.items.iter().any(|i| matches!(i, Item::PushTransform { .. })), "{style}");
    }
}

#[test]
fn a_matrix_that_only_moves_or_cannot_be_undone_is_not_a_turn() {
    for style in ["transform: translate(10px, 5px)", "transform: scale(1)", "transform: rotate(0deg)", "transform: scale(0)"] {
        assert!(page(&box_with(style)).layout.turns.is_empty(), "{style}");
    }
}

#[test]
fn a_click_lands_on_the_turned_box() {
    let p = page(&format!("<div id=o style='position: relative'>{}</div>", box_with("transform: rotate(90deg)").replace("<div class=r>", "<div id=a class=r>")));
    let (doc, st, lay) = (&p.doc, &p.styles, &p.layout);
    let name = |x: f32, y: f32| hit::hit_test(doc, st, lay, x, y).map(|n| doc.attr(n, bare_html::dom::Atom::ID).unwrap_or(doc.element_name(n)).to_string());
    // The red half is on top after the turn: x 75..125, y 25..75.
    assert_eq!(name(100.0, 30.0).as_deref(), Some("a"));
    // Under the turn, outside the old box: the box.
    assert_eq!(name(100.0, 120.0).as_deref(), Some("div"));
    // Where the old box was and the new one is not.
    assert_ne!(name(55.0, 75.0).as_deref(), Some("a"));
    assert_ne!(name(145.0, 75.0).as_deref(), Some("div"));
}

#[test]
fn the_bounds_hold_the_turned_box() {
    let p = page(&box_with("transform: rotate(90deg)"));
    let mut ext = Vec::new();
    bare_paint::display::extents(&p.styles, &p.layout, &mut ext);
    let i = p.layout.turns[0].frag as usize;
    assert_eq!(ext[i], [75.0, 25.0, 125.0, 125.0]);
}

#[test]
fn a_band_that_shows_only_the_turned_box_still_draws_it() {
    // The box is at y 50..100 before the turn, and y 25..125 after: a band at y 110..125 meets it only after the turn.
    let p = page(&box_with("transform: rotate(90deg)"));
    let areas = bare_layout::scroll::areas(&p.doc, &p.styles, &p.layout);
    let mut ext = Vec::new();
    bare_paint::display::extents(&p.styles, &p.layout, &mut ext);
    let mut painter = Painter::new();
    painter.build_band(&p.doc, &p.styles, &p.layout, &areas, bare_paint::canvas::IRect { x0: 0, y0: 110, x1: 300, y1: 125 }, &ext);
    assert!(painter.list.items.iter().any(|i| matches!(i, Item::PushTransform { .. })));
}
