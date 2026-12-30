//! Tests of flexible tracks whose factors are less than one in sum, which a page shows while `0fr` goes to `1fr`. The numbers are the ones of
//! Chrome 155.

use crate::block::tests::rect;

/// The heights of the container and of its items.
fn heights(css: &str, items: &str, n: usize) -> Vec<f32> {
    let html = format!("<div id=g>{items}</div>");
    let css = format!("#g {{ display: grid; {css} }}");
    let ids = ["g", "a", "b", "c"];
    ids[..=n].iter().map(|id| rect(&html, &css, id).h).collect()
}

const A: &str = "<div id=a style='min-height:0'><div style='height:200px'></div></div>";
const B: &str = "<div id=b style='overflow:hidden'><div style='height:100px'></div></div>";

#[test]
fn a_small_fr_takes_its_part_of_the_content() {
    assert_eq!(heights("grid-template-rows: .3fr", A, 1), [60.0, 18.0]);
    assert_eq!(heights("grid-template-rows: 0fr", A, 1), [0.0, 0.0]);
    assert_eq!(heights("grid-template-rows: 1fr", A, 1), [200.0, 200.0]);
    assert_eq!(heights("grid-template-rows: .25fr .25fr", &format!("{A}{B}"), 2), [100.0, 25.0, 25.0]);
    assert_eq!(heights("grid-template-rows: .3fr; min-height: 100px", A, 1), [100.0, 30.0]);
}

/// An item with an automatic minimum keeps its content, also in a row of `0fr`.
#[test]
fn an_automatic_minimum_holds_a_small_fr_open() {
    let a = "<div id=a><div style='height:200px'></div></div>";
    assert_eq!(heights("grid-template-rows: 0fr", a, 1), [200.0, 200.0]);
    let a = "<div id=a style='min-height:50px'><div style='height:200px'></div></div>";
    assert_eq!(heights("grid-template-rows: 0fr", a, 1), [50.0, 50.0]);
}
