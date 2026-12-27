//! A kept layout is not used again when a face loaded: the text has other widths. The same dirty list that keeps everything for a window with the
//! same fonts lays out all again after a load. The requests of a layout are on `Layout::font_requests`.

use crate::keep::Kept;
use crate::web;
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_html::tree;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("../tests/fonts/Lato-Regular-subset.ttf");
const FACE: &str = "@font-face { font-family: Lato; src: url(l.ttf) }";

fn width_of_x(layout: &crate::fragment::Layout, doc: &bare_html::dom::Document) -> f32 {
    let x = crate::block::tests::find(doc, "x");
    layout.fragments.iter().find(|f| f.node == x).unwrap().rect.w
}

#[test]
fn a_layout_after_a_load_lays_out_all_again() {
    let mut doc = tree::parse("<span id=x style='display:inline-block;font-family:Lato;font-size:16px'>Wilfred</span>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, FACE, Origin::Author);
    let styles = rules.compute(&doc);
    let set = FontSet::new(rules.font_faces());
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set.clone()), true);
    web::install(Some(registry.clone()));

    let first = crate::layout_kept(&doc, &styles, (800.0, 600.0), u64::MAX, None, None);
    assert_eq!(first.font_requests, vec![0], "the face is asked for");
    let before = width_of_x(&first, &doc);

    let mut loaded = set;
    loaded.set_state(0, State::Loaded(Arc::from(LATO)));
    registry.set_faces(Rc::new(loaded), false);
    // Nothing is dirty. A kept layout would copy the old widths.
    let dirty = vec![false; doc.len()];
    let kept: Option<Kept> = first.kept;
    let second = crate::layout_kept(&doc, &styles, (800.0, 600.0), u64::MAX, kept, Some(&dirty));
    web::install(None);
    assert!(second.font_requests.is_empty());
    assert!((width_of_x(&second, &doc) - before).abs() > 0.2, "{before} then {}", width_of_x(&second, &doc));
}
