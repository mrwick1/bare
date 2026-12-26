//! An inline box that fades, has a filter or sticks paints as one unit: its text goes with its background.

use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree;
use bare_paint::canvas::Canvas;
use bare_paint::display::{DisplayList, Item};
use bare_paint::Painter;

fn run(css: &str) -> (Vec<Item>, Vec<u32>) {
    let mut doc = tree::parse("<body>a <span>WWW <b>W</b></span> b");
    let viewport = (300.0, 60.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, &format!("body {{ margin: 0 }} span {{ background: red; {css} }}"), Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut list = DisplayList::new();
    list.build(&doc, &styles, &layout, (300, 60));
    let mut canvas = Canvas::new(300, 60);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    (list.items, canvas.pixels.to_vec())
}

#[test]
fn the_text_of_a_faded_inline_box_fades() {
    let (items, px) = run("opacity: 0.4");
    let place = |f: &dyn Fn(&Item) -> bool| items.iter().position(f).unwrap();
    let (open, close) = (place(&|i| matches!(i, Item::PushLayer { .. })), place(&|i| matches!(i, Item::PopLayer)));
    let texts: Vec<usize> = items.iter().enumerate().filter(|(_, i)| matches!(i, Item::Text { .. })).map(|(k, _)| k).collect();
    assert_eq!(texts.iter().filter(|&&k| open < k && k < close).count(), 2, "{items:?}");
    // On the red box, no pixel is as dark as the letters outside it.
    assert!(!(20..60).any(|x| (0..30).any(|y| px[y * 300 + x] & 0xff_ffff < 0x40_0000)));
}

#[test]
fn a_filter_takes_the_text_too() {
    let (_, px) = run("filter: invert(1)");
    assert!((20..60).any(|x| (0..30).any(|y| px[y * 300 + x] & 0xff_ffff == 0xff_ffff)) , "white letters");
}
