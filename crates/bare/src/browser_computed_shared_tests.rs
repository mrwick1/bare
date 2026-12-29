//! A window frame and the reads of a script can hold the same styles. A read after a change then updates a copy: the page is not styled again.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn a_read_after_a_change_keeps_its_cascade_when_a_frame_holds_it() {
    let page = "<!doctype html><style>.a{width:10px;color:red}.b{width:20px;color:blue}p:first-child{height:7px}</style><p id=x class=a>one<p id=y>two";
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let js = |b: &mut Browser, src: &str| {
        let v = b.run_script(src).expect("script");
        b.it.display(v)
    };
    assert_eq!(js(&mut b, "var x = document.getElementById('x'); x.offsetWidth"), "10");
    let before = b.computed_stats();
    let frame = b.restyle().expect("styles");
    assert_eq!(b.computed_stats().computes, before.computes, "the frame takes the styles of the read");
    let v = b.run_script("x").expect("script");
    let el = b.node(v).expect("x");
    let old = frame.style(el).cloned();
    assert_eq!(js(&mut b, "x.className = 'b'; x.offsetWidth + ' ' + getComputedStyle(x).color + ' ' + x.offsetHeight"), "20 rgb(0, 0, 255) 7");
    assert_eq!(b.computed_stats().computes, before.computes, "the read updates a copy");
    assert!(frame.style(el).cloned() == old, "the styles of the frame stay as they were");
    // The copy is the only owner now: the next read updates it in place.
    assert_eq!(js(&mut b, "x.className = 'a'; x.offsetWidth + ' ' + getComputedStyle(x).color"), "10 rgb(255, 0, 0)");
    assert_eq!(b.computed_stats().computes, before.computes);
}
