//! `shape-outside`: the lines follow the shape of a float. A letter is 9.6px wide.

use crate::block::tests::rect;

/// The left edge of the inline box `id`. The lines are 20px high.
fn left(css: &str, id: &str) -> f32 {
    let html = "<div id=f></div><b id=a>aa</b><br><b id=b>bb</b><br><b id=c>cc</b><br><b id=d>dd</b><br><b id=e>ee</b><br><b id=g>gg</b><p id=p>x</p>";
    let base = "body { margin: 0; width: 400px; font: 16px/20px monospace } b { background: red; font-weight: 400 } #f { float: left; width: 100px; height: 100px } #p { overflow: hidden; margin: -120px 0 0 }";
    rect(html, &format!("{base} #f {{ {css} }}"), id).x
}

#[test]
fn lines_follow_a_polygon() {
    let css = "shape-outside: polygon(0 0, 100px 0, 0 100px)";
    // Each line starts where the shape is widest over its height: at its top.
    let near = |id, x: f32| assert!((left(css, id) - x).abs() < 1.01, "{id}: {}", left(css, id));
    near("a", 100.0);
    near("b", 80.0);
    near("e", 20.0);
    near("g", 0.0);
    // A block still goes around the box.
    assert_eq!(left(css, "p"), 100.0);
}

#[test]
fn circles_margins_and_boxes() {
    let circle = "shape-outside: circle(50%)";
    assert!((left(circle, "c") - 100.0).abs() < 0.5);
    assert!((left(circle, "a") - 90.0).abs() < 1.5, "{}", left(circle, "a"));
    assert!((left(&format!("shape-outside: circle(50px at 50px 50px); shape-margin: 10px; margin-right: 30px"), "c") - 110.0).abs() < 1.0);
    // The margin of the shape does not go out of the margin box.
    assert_eq!(left(&format!("{circle}; shape-margin: 10px"), "c"), 100.0);
    assert_eq!(left("margin-right: 30px; shape-outside: border-box", "a"), 100.0);
    assert_eq!(left("margin-right: 30px", "a"), 130.0);
}

#[test]
fn a_right_float() {
    let css = "float: right; shape-outside: polygon(100px 0, 100px 100px, 0 100px)";
    assert_eq!(left(css, "a"), 0.0);
}
