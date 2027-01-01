//! Which files text asks for while the file of an earlier family is on its way.

use crate::{block::tests::run_in, web};
use bare_css::cascade::{Origin, RuleSet};
use bare_css::font_set::{FontSet, State};
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("../tests/fonts/Lato-Regular-subset.ttf");
const CSS: &str = "@font-face { font-family: A; src: url(a.ttf) } @font-face { font-family: B; src: url(b.ttf) }";

/// The faces that `text` in `A, B` asks for, with `A` in the state `a`.
fn asked(a: State, text: &str) -> Vec<u16> {
    let mut doc = bare_html::tree::parse("<p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, CSS, Origin::Author);
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, a);
    let r = Rc::new(web::Registry::new());
    r.set_faces(Rc::new(set), true);
    web::install(Some(r));
    let (_, layout) = run_in(&format!("<span style='font-family: A, B, sans-serif'>{text}</span>"), CSS, "");
    web::install(None);
    layout.font_requests
}

#[test]
fn a_family_after_one_that_loads_is_not_asked_for() {
    assert_eq!(asked(State::Unloaded, "Wil"), [0]);
    assert!(asked(State::Loading, "Wil").is_empty());
}

#[test]
fn a_family_after_one_that_cannot_draw_the_letter_is_asked_for() {
    assert_eq!(asked(State::Failed, "Wil"), [1]);
    assert_eq!(asked(State::Loaded(Arc::from(LATO)), "Wi\u{4e2d}l"), [1]);
    assert!(asked(State::Loaded(Arc::from(LATO)), "Wil").is_empty());
}
