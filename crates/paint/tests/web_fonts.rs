//! Text in a web face is drawn from the glyph list of the face: where layout puts the end of the text, the ink ends.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_html::tree;
use bare_layout::face_tables::FaceTables;
use bare_layout::web;
use bare_paint::canvas::Canvas;
use bare_paint::Painter;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");
const FACE: &str = "@font-face { font-family: Lato; src: url(l.ttf) }";

fn page(text: &str, loaded: bool) -> Canvas<'static> {
    let html = format!("<style>{FACE} body {{ margin: 0; background: #fff; color: #000; font: 40px Lato, sans-serif }}</style><p>{text}</p>");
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
    if loaded {
        set.set_state(0, State::Loaded(Arc::from(LATO)));
    }
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(600, 200);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    web::install(None);
    canvas
}

fn ink(c: &Canvas) -> Vec<(u32, u32)> {
    (0..200).flat_map(|y| (0..600).map(move |x| (x, y))).filter(|&(x, y)| c.pixel(x, y) & 0xff < 0x80).collect()
}

#[test]
fn the_ink_of_a_web_face_ends_where_layout_puts_the_text() {
    let text = "AVATAR Wilfred";
    let t = FaceTables::new(Arc::from(LATO), &[]).unwrap();
    let wide = t.unit_width(text, 0..text.len()) as f32 * 40.0 / (1000 * bare_layout::font::FINE) as f32;
    let right = ink(&page(text, true)).iter().map(|p| p.0).max().unwrap() as f32;
    assert!((right - wide).abs() < 6.0, "the ink ends (the last letter has a side bearing) at {right}, layout says {wide}");
}

#[test]
fn a_face_that_is_not_loaded_draws_the_fallback() {
    assert_ne!(ink(&page("Wil", true)), ink(&page("Wil", false)));
    assert!(!ink(&page("Wil", true)).is_empty());
}
