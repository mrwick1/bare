//! A `::first-letter` with the same font is kerned with the text after it, as Chrome 159 does it (`Versatile` on vuejs.org).

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_layout::web;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("fonts/Lato-Regular-subset.ttf");

/// The place of the picture after `Vy` in a block with this style of the first letter.
fn end(letter: &str) -> f32 {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><style>@font-face {{ font-family: Page; src: url(x) }} body {{ margin: 0; font: 40px Page }} p::first-letter {{ {letter} }}</style><p>Vy<img style=\"width:7px;height:1px\"></p>"));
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
    let mut styles = rules.compute(&doc);
    bare_css::generated::sync(&mut doc, &mut styles);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    web::install(None);
    layout.fragments.iter().find(|f| doc.is_html(f.node, "img")).expect("the picture").rect.x
}

#[test]
fn the_first_letter_keeps_the_kerning() {
    let (one, red) = (end(""), end("color: red"));
    assert!((one - red).abs() < 0.05, "{one} {red}");
    // Another size of the font ends it: the two letters stand apart.
    assert!(end("font-size: 40.04px") > one + 0.4);
}
