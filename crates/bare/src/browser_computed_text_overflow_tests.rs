//! `getComputedStyle(x).textOverflow`.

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

#[test]
fn text_overflow_is_computed() {
    let read = "getComputedStyle(document.getElementById('e')).textOverflow";
    for (style, want) in [("", "clip"), ("text-overflow:ellipsis", "ellipsis"), ("text-overflow:clip", "clip"), ("text-overflow:bogus", "clip")] {
        let page = format!("<!doctype html><div id=e style='{style}'>x</div>");
        assert_eq!(js(&page, read), want, "{style}");
    }
}
