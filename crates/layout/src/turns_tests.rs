//! `translate`, `rotate`, `scale`, `offset-path`, `perspective` and the 3D space.

use crate::block::tests::{find, rect, run};
use bare_css::transform::{Mat, apply};

const BOX: &str = "body { margin: 0 } #a { position: absolute; left: 100px; top: 100px; width: 100px; height: 40px } ";

fn turn(html: &str, css: &str, id: &str) -> Option<Mat> {
    let (doc, layout) = run(html, &format!("{BOX}{css}"));
    layout.turn_of(find(&doc, id)).map(|t| t.m)
}

/// Where the top left corner of `#a` goes.
fn corner(css: &str) -> (f32, f32) {
    let m = turn("<div id=a></div>", &format!("#a {{ {css} }}"), "a").expect("a turn");
    let (x, y) = apply(m, 100.0, 100.0);
    (x.round(), y.round())
}

#[test]
fn the_longhands_go_before_transform() {
    let at = |css: &str| { let r = rect("<div id=a></div>", &format!("{BOX}#a {{ {css} }}"), "a"); (r.x, r.y) };
    assert_eq!(at("translate: 10px 50%"), (110.0, 120.0));
    assert_eq!(at("translate: 10px; transform: translateY(5px)"), (110.0, 105.0));
    assert_eq!(at("transform: translate(calc(10% + 3px), 2px)"), (113.0, 102.0));
    assert_eq!(corner("scale: 2"), (50.0, 80.0));
    assert_eq!(corner("scale: 2 1; translate: 10px"), (60.0, 100.0));
    assert_eq!(corner("rotate: 90deg"), (170.0, 70.0));
    assert_eq!(corner("rotate: 90deg; transform: translateX(10px)"), (170.0, 80.0));
    assert_eq!(corner("transform: translate(calc(10% + 3px), 0) scale(2)"), (63.0, 80.0));
}

#[test]
fn a_path_places_the_middle_of_the_box() {
    // The path starts at the corner of the box, and its middle goes there: 20 px up. `rotate` turns that move too.
    assert_eq!(corner("offset-path: path('M0 0 L100 0'); offset-distance: 50%; rotate: 180deg"), (200.0, 160.0));
    let at = rect("<div id=a></div>", &format!("{BOX}#a {{ offset-path: path('M0 0 L100 0'); offset-distance: 30px }}"), "a");
    assert_eq!((at.x, at.y), (80.0, 80.0));
    assert_eq!(corner("offset-path: path('M0 0 L0 100'); offset-distance: 0"), (120.0, 50.0));
}

#[test]
fn the_perspective_of_the_parent_makes_far_sides_small() {
    let html = "<div id=p><div id=c></div></div>";
    let css = "#p { width: 100px; height: 100px; perspective: 100px } #c { height: 100px; transform: rotateY(60deg) }";
    let m = turn(html, css, "c").unwrap();
    let (left, right) = (apply(m, 0.0, 0.0), apply(m, 100.0, 0.0));
    // The right side goes away.
    assert!(right.1 > 10.0 && left.1 < -10.0, "{left:?} {right:?}");
    assert_eq!(turn(html, &css.replace("transform: rotateY(60deg)", ""), "c"), None);
    // `scale(0)` keeps a matrix that shows nothing.
    assert_eq!(turn("<div id=a></div>", "#a { transform: scale(0) }", "a").map(|m| m[0]), Some(0.0));
}

#[test]
fn the_back_of_a_card() {
    let html = "<div id=s><div id=card><div id=front></div><div id=back></div></div></div>";
    let css = |turn: &str| format!("#s {{ perspective: 500px }} #card, #front, #back {{ width: 100px; height: 60px }} #card {{ transform-style: preserve-3d; transform: {turn} }} #front, #back {{ backface-visibility: hidden }} #back {{ transform: rotateY(180deg) }}");
    let shown = |css: &str, id: &str| turn(html, css, id).is_none_or(|m| bare_css::transform::invert(m).is_some());
    let flat = css("none");
    assert!(shown(&flat, "front") && !shown(&flat, "back"));
    let over = css("rotateY(180deg)");
    assert!(!shown(&over, "front") && shown(&over, "back"));
}
