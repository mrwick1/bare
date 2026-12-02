//! `getBoundingClientRect` and `elementFromPoint` of a box that `transform` turns by any angle, scales or skews.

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
    format!("<!doctype html><style>body {{ margin: 0 }}</style><div id=a style='margin: 50px 0 0 50px; width: 100px; height: 50px; {style}'></div>")
}

const BOX: &str = "var r = document.getElementById('a').getBoundingClientRect(); [Math.round(r.x * 100) / 100, Math.round(r.y * 100) / 100, Math.round(r.width * 100) / 100, Math.round(r.height * 100) / 100].join()";

#[test]
fn the_bounding_box_of_a_scale_is_the_scaled_box() {
    assert_eq!(js(&page("transform: scale(2)"), BOX), "0,25,200,100");
    assert_eq!(js(&page("transform: scale(0.5, 2)"), BOX), "75,25,50,100");
}

#[test]
fn the_bounding_box_of_an_angle_holds_the_four_corners() {
    // 100 by 50 turned by 45 degrees: (100 + 50) * 0.7071 on each side, about the middle (100, 75).
    assert_eq!(js(&page("transform: rotate(45deg)"), BOX), "46.97,21.97,106.07,106.07");
}

#[test]
fn a_point_in_the_turned_box_and_not_in_the_old_one_finds_it() {
    let src = "var e = document.elementFromPoint(133, 108); e && e.id";
    assert_eq!(js(&page("transform: rotate(45deg)"), src), "a");
    assert_ne!(js(&page(""), src), "a");
}

#[test]
fn the_layout_size_does_not_change() {
    assert_eq!(js(&page("transform: rotate(45deg) scale(2)"), "var e = document.getElementById('a'); [e.offsetWidth, e.offsetHeight].join()"), "100,50");
}
