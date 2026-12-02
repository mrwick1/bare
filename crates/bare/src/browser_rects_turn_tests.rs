//! `getBoundingClientRect`, `getClientRects` and `elementFromPoint` of a box that `transform` turns or flips.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(page: &str, src: &str) -> String {
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("error:{e:?}"),
    }
}

fn page(style: &str) -> String {
    format!("<!doctype html><style>body {{ margin: 0 }}</style><div id=a style='margin: 50px 0 0 50px; width: 100px; height: 50px; {style}'><div id=c style='width: 50px; height: 50px'></div></div>")
}

const BOX: &str = "var r = document.getElementById('a').getBoundingClientRect(); [r.x, r.y, r.width, r.height].join()";

#[test]
fn the_bounding_box_of_a_quarter_turn_is_the_turned_box() {
    assert_eq!(js(&page("transform: rotate(90deg)"), BOX), "75,25,50,100");
    assert_eq!(js(&page("transform: rotate(90deg); transform-origin: 0 0"), BOX), "0,50,50,100");
    assert_eq!(js(&page("transform: scaleX(-1)"), BOX), "50,50,100,50");
    assert_eq!(js(&page(""), BOX), "50,50,100,50");
}

#[test]
fn a_box_inside_a_turned_box_is_turned_with_it() {
    // The child is the left half (x 50..100, y 50..100 before the turn). After a quarter turn it is at the top: x 75..125, y 25..75.
    let src = "var r = document.getElementById('c').getBoundingClientRect(); [r.x, r.y, r.width, r.height].join()";
    assert_eq!(js(&page("transform: rotate(90deg)"), src), "75,25,50,50");
}

#[test]
fn the_sizes_of_the_layout_stay() {
    let src = "var a = document.getElementById('a'); [a.offsetWidth, a.offsetHeight, a.getClientRects().length, a.getClientRects()[0].width].join()";
    assert_eq!(js(&page("transform: rotate(90deg)"), src), "100,50,1,50");
}

#[test]
fn a_point_on_the_turned_box_is_its_element() {
    let at = |x: u32, y: u32| js(&page("transform: rotate(90deg)"), &format!("var e = document.elementFromPoint({x}, {y}); e ? e.id || e.tagName : 'none'"));
    assert_eq!(at(100, 30), "c");
    assert_eq!(at(100, 100), "a");
    // The old place of the box that the turn left.
    assert_ne!(at(55, 75), "a");
    assert_ne!(at(55, 75), "c");
}
