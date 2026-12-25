//! `isolation` in the style object and in `getComputedStyle`.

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
fn isolation_is_computed() {
    let read = "getComputedStyle(document.getElementById('e')).isolation";
    for (style, want) in [("", "auto"), ("isolation:isolate", "isolate"), ("isolation:auto", "auto"), ("isolation:bad", "auto")] {
        let page = format!("<!doctype html><div id=e style='{style}'>x</div>");
        assert_eq!(js(&page, read), want, "{style}");
    }
}

#[test]
fn isolation_is_set_from_a_script() {
    let page = "<!doctype html><div id=e>x</div>";
    let src = "var e = document.getElementById('e'); e.style.isolation = 'isolate'; e.style.isolation + '|' + getComputedStyle(e).isolation";
    assert_eq!(js(page, src), "isolate|isolate");
}
