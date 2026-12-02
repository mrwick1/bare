//! `transform-origin` in the style object and in `getComputedStyle`.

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
fn the_origin_is_computed() {
    let read = "getComputedStyle(document.getElementById('e')).transformOrigin";
    for (style, want) in [("", "50% 50%"), ("transform-origin:0 0", "0px 0px"), ("transform-origin:left", "0% 50%"), ("transform-origin:10px bottom", "10px 100%"), ("transform-origin:bad", "50% 50%")] {
        let page = format!("<!doctype html><div id=e style='{style}'>x</div>");
        assert_eq!(js(&page, read), want, "{style}");
    }
}

#[test]
fn the_origin_is_set_from_a_script() {
    let page = "<!doctype html><div id=e>x</div>";
    let src = "var e = document.getElementById('e'); e.style.transformOrigin = 'right top'; e.style.transformOrigin + '|' + getComputedStyle(e).transformOrigin";
    assert_eq!(js(page, src), "right top|100% 0%");
}
