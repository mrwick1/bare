//! A request for bold or italic that a web face cannot serve is drawn heavier or slanted, and the advances stay, as in Chrome.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_html::tree;
use bare_layout::web;
use bare_paint::canvas::Canvas;
use bare_paint::Painter;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");

const INTER: &[u8] = include_bytes!("../../layout/tests/fonts/Inter-var-subset.ttf");

fn page(style: &str) -> Canvas<'static> {
    page_of(&mut Painter::new(), LATO, style)
}

fn page_of(painter: &mut Painter, font: &'static [u8], style: &str) -> Canvas<'static> {
    // Lato has one weight, and Inter has them all.
    let weights = if font.as_ptr() == INTER.as_ptr() { "font-weight: 100 900;" } else { "" };
    let html = format!("<style>@font-face {{ font-family: Lato; {weights} src: url(l.ttf) }} body {{ margin: 0; background: #fff; color: #000; font: 40px Lato }}</style><p style=\"{style}\">Wilfred</p>");
    let mut doc = tree::parse(&html);
    let viewport = (600.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(t) = source {
            rules.add(&mut doc, &t, Origin::Author);
        }
    }
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(font)));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(600, 200);
    painter.paint(&doc, &styles, &layout, &mut canvas);
    web::install(None);
    canvas
}

fn dark(c: &Canvas) -> u64 {
    (0..200).flat_map(|y| (0..600).map(move |x| (x, y))).map(|(x, y)| 255 - (c.pixel(x, y) & 0xff) as u64).sum()
}

#[test]
fn bold_with_no_bold_face_has_more_ink() {
    let (plain, bold) = (dark(&page("")), dark(&page("font-weight: 700")));
    assert!(bold as f64 > plain as f64 * 1.12, "plain {plain}, bold {bold}");
}

#[test]
fn italic_with_no_italic_face_moves_the_ink() {
    assert_ne!(dark(&page("")), dark(&page("font-style: italic"))); // same ink, other places
    let (a, b) = (page(""), page("font-style: italic"));
    assert!((0..600).any(|x| (0..200).any(|y| a.pixel(x, y) != b.pixel(x, y))));
}

#[test]
fn bold_and_regular_on_one_page_each_keep_their_own_look() {
    // Regular text first makes the instance of the face: the bold line must not reuse it.
    let html = "<!doctype html><style>@font-face { font-family: Lato; src: url(l.ttf) } body { margin: 0; background: #fff; color: #000; font: 40px Lato } p { margin: 0 }</style><p>Wilfred</p><p style=\"font-weight: 700\">Wilfred</p>";
    let mut doc = tree::parse(html);
    let viewport = (600.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(t) = source {
            rules.add(&mut doc, &t, Origin::Author);
        }
    }
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(LATO)));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(600, 200);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    web::install(None);
    let rows = |y0: u32, y1: u32| -> u64 { (y0..y1).flat_map(|y| (0..600).map(move |x| (x, y))).map(|(x, y)| 255 - (canvas.pixel(x, y) & 0xff) as u64).sum() };
    let (first, second) = (rows(0, 50), rows(50, 100));
    assert!(second as f64 > first as f64 * 1.1, "regular {first}, bold {second}");
}

#[test]
fn a_painter_that_is_used_again_does_not_draw_the_glyphs_of_the_faces_before() {
    // The numbers of the instances start again with each set of rules: the masks of the old ones must go.
    let mut painter = Painter::new();
    let light = page_of(&mut painter, INTER, "font-weight: 300");
    let heavy = page_of(&mut painter, INTER, "font-weight: 900");
    assert!(dark(&heavy) > dark(&light));
    assert!(heavy.pixels == page_of(&mut Painter::new(), INTER, "font-weight: 900").pixels);
}

#[test]
fn a_bold_bar_is_one_shape() {
    // The top of the `l` in Chrome 159, and the next row.
    let c = page("font-weight: 700");
    let row = |y| [53, 54, 57, 58].map(|x| c.pixel(x, y) & 0xff);
    assert_eq!([row(8), row(9)], [[242, 236, 236, 255], [85, 0, 0, 224]]);
}
