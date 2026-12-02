//! `getComputedStyle(x).webkitLineClamp` and `display: -webkit-box`.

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
fn line_clamp_is_computed() {
    let read = "getComputedStyle(document.getElementById('e')).webkitLineClamp";
    for (style, want) in [("", "none"), ("-webkit-line-clamp:2", "2"), ("-webkit-line-clamp:none", "none"), ("-webkit-line-clamp:0", "none"), ("-webkit-line-clamp:1.5", "none")] {
        let page = format!("<!doctype html><div id=e style='{style}'>x</div>");
        assert_eq!(js(&page, read), want, "{style}");
    }
}

#[test]
fn display_webkit_box_is_a_block() {
    let page = "<!doctype html><span id=e style='display:-webkit-box'>x</span>";
    assert_eq!(js(page, "getComputedStyle(document.getElementById('e')).display"), "block");
}
