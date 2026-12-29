//! A fixed box inside another fixed box paints and is hit in the stacking context of the outer one, as in Chrome.

use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::dom::Atom;
use bare_html::tree;

/// The id of the element at (20, 20), from the hit test and from the color of the pixel. The background of `#a` is 0x0a0000, and so on.
fn top(html: &str) -> (String, u32) {
    let mut doc = tree::parse(html);
    let mut rules = RuleSet::new((300.0, 400.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body{margin:0} .f{position:fixed;inset:0} .r{position:relative;height:100px} #o{background:#010000} #a{background:#0a0000} #b{background:#0b0000}", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (300.0, 400.0));
    let n = crate::hit::hit_test(&doc, &styles, &layout, 20.0, 20.0).unwrap();
    let canvas = crate::capture(&doc, &styles, &layout, 300, 400);
    (doc.attr(n, Atom::ID).unwrap_or("").to_string(), canvas.pixel(20, 20) & 0x00ff_ffff)
}

#[test]
fn a_fixed_box_is_over_the_earlier_box_of_the_fixed_box_that_holds_it() {
    let page = |z: &str| top(&format!("<div id=o class=f style='z-index:99999;display:grid'><div id=a class=r style='overflow:hidden'></div><div id=b class=f style='{z}'></div></div>"));
    assert_eq!(page("z-index:10000"), ("b".into(), 0x0b0000));
    assert_eq!(page(""), ("b".into(), 0x0b0000), "with z-index auto too");
    assert_eq!(page("z-index:-1"), ("a".into(), 0x0a0000), "a negative one is under the content of the outer box");
}

#[test]
fn a_backdrop_stays_under_the_panel_of_the_same_dialog() {
    let page = |a: &str, b: &str| top(&format!("<div id=o class=f style='z-index:50'><div id=b class=f style='{b}'></div><div><div id=a class=r style='{a}'></div></div></div>"));
    assert_eq!(page("z-index:20", "z-index:10"), ("a".into(), 0x0a0000));
    assert_eq!(page("", ""), ("a".into(), 0x0a0000));
}

#[test]
fn a_context_between_the_two_gives_the_place() {
    let html = "<div id=o class=f style='z-index:50'><div style='position:relative;z-index:1'><div id=b class=f style='z-index:900'></div></div><div id=a class=r style='z-index:2'></div></div>";
    assert_eq!(top(html), ("a".into(), 0x0a0000));
}

#[test]
fn a_fixed_box_of_a_lower_fixed_box_is_under_a_higher_one() {
    let html = "<div id=o class=f style='z-index:1'><div id=b class=f style='z-index:900'></div></div><div id=a class=f style='z-index:2'></div>";
    assert_eq!(top(html), ("a".into(), 0x0a0000));
}
