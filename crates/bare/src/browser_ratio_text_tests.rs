//! The text of `aspect-ratio` in `getComputedStyle`: `auto` with a ratio keeps its `auto`.
use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn a_ratio_with_auto_keeps_the_word() {
    let page = "<!doctype html><p style='aspect-ratio:2'></p><p style='aspect-ratio:auto 2 / 1'></p><p></p>";
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let v = b.run_script("[...document.querySelectorAll('p')].map(function (p) { return getComputedStyle(p).aspectRatio }).join()").expect("script");
    assert_eq!(b.it.display(v), "2 / 1,auto 2 / 1,auto");
}
