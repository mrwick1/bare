//! The default style sheet: a closed `dialog` does not show, and `sup` and `sub` are small and off the baseline.

use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree;
use bare_layout::fragment::Kind;

/// The text fragments of a page: the top and the height.
fn texts(html: &str) -> Vec<(f32, f32)> {
    let mut doc = tree::parse(html);
    let viewport = (400.0, 300.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    layout.fragments.iter().filter(|f| matches!(f.kind, Kind::Text { .. })).map(|f| (f.rect.y, f.rect.h)).collect()
}

#[test]
fn a_dialog_shows_only_when_it_is_open() {
    assert_eq!(texts("<!doctype html><dialog>a</dialog>").len(), 0);
    assert_eq!(texts("<!doctype html><dialog open>a</dialog>").len(), 1);
}

#[test]
fn sup_and_sub_leave_the_baseline() {
    let t = texts("<!doctype html><p>a<sup>b</sup><sub>c</sub></p>");
    let bottom = |i: usize| t[i].0 + t[i].1;
    assert!(t[1].1 < t[0].1 && t[2].1 < t[0].1, "{t:?}");
    assert!(bottom(1) < bottom(0) && bottom(2) > bottom(1) + 4.0, "{t:?}");
}
