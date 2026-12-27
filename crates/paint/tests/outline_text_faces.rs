//! Text that is drawn as outlines (a gradient, a turn, a line around the letters) has the face and the places of plain text.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_html::tree;
use bare_layout::web;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");

fn page(body: &str) -> Canvas<'static> {
    let html = format!("<style>@font-face{{font-family:Lato;src:url(l.ttf)}}body{{margin:0;background:#fff;color:#000;font:40px Lato}}svg{{display:block}}</style>{body}");
    let mut doc = tree::parse(&html);
    let viewport = (400.0, 200.0);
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
    let mut canvas = Canvas::new(400, 200);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    web::install(None);
    canvas
}

fn ink(c: &Canvas, x: u32, y: u32) -> u64 {
    255 - (c.pixel(x, y) & 0xff) as u64
}

/// The part of the ink that is not the same in both pictures.
fn apart(a: &Canvas, b: &Canvas) -> f64 {
    let all = || (0..200).flat_map(|y| (0..400).map(move |x| (x, y)));
    let gap: u64 = all().map(|(x, y)| ink(a, x, y).abs_diff(ink(b, x, y))).sum();
    gap as f64 / all().map(|(x, y)| ink(a, x, y)).sum::<u64>() as f64
}

/// The first and the last column with ink.
fn span(c: &Canvas) -> (u32, u32) {
    let has = |x: &u32| (0..200).any(|y| ink(c, *x, y) > 40);
    ((0..400).find(has).expect("ink"), (0..400).rev().find(has).expect("ink"))
}

const RAMP: &str = "<linearGradient id=g><stop offset=0 stop-color=black /><stop offset=1 stop-color=black /></linearGradient>";

fn svg(rest: &str) -> Canvas<'static> {
    page(&format!("<svg width=400 height=200>{RAMP}{rest}</svg>"))
}

#[test]
fn svg_text_with_a_gradient_has_the_face_of_plain_text() {
    let gap = apart(&svg("<text x=10 y=60>Wilfred</text>"), &svg("<text x=10 y=60 fill='url(#g)'>Wilfred</text>"));
    assert!(gap < 0.12, "{gap}");
}

#[test]
fn turned_svg_text_has_the_face_of_plain_text() {
    // A half turn about the middle of the picture, twice: once here, and once in the test.
    let (plain, turned) = (svg("<text x=10 y=60>Wilfred</text>"), svg("<text x=10 y=60 transform='rotate(180 200 100)'>Wilfred</text>"));
    let ((a, b), (c, d)) = (span(&plain), span(&turned));
    assert!(a.abs_diff(399 - d) <= 1 && b.abs_diff(399 - c) <= 1, "{a} {b} {c} {d}");
}

#[test]
fn a_line_around_letters_follows_the_face_of_the_letters() {
    let (plain, line) = (page("Wilfred"), page("<span style='color:transparent;-webkit-text-stroke:1px #000'>Wilfred</span>"));
    let ((a, b), (c, d)) = (span(&plain), span(&line));
    assert!(a.abs_diff(c) <= 1 && b.abs_diff(d) <= 1, "{a} {b} {c} {d}");
}
