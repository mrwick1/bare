//! `getComputedStyle(x).strokeDasharray` and `strokeDashoffset`: the values the SVG painter reads (issue #1211).

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(page: &str, src: &str) -> String {
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("error:{e:?}"),
    }
}

#[test]
fn stroke_dash_reads_as_chrome_writes_it() {
    let read = "var cs = getComputedStyle(document.querySelector('circle')); cs.strokeDasharray + '|' + cs.getPropertyValue('stroke-dashoffset')";
    for (attrs, want) in [
        ("", "none|0px"),
        ("stroke-dasharray='4 2'", "4px, 2px|0px"),
        ("stroke-dasharray='4,2.5px' stroke-dashoffset='3'", "4px, 2.5px|3px"),
        ("stroke-dasharray='5'", "5px|0px"),
        ("stroke-dasharray='none'", "none|0px"),
        ("style='stroke-dasharray: 1 2; stroke-dashoffset: -1px' stroke-dasharray='9'", "1px, 2px|-1px"),
    ] {
        let page = format!("<!doctype html><svg><circle r=20 cx=30 cy=30 stroke=black {attrs}/></svg>");
        assert_eq!(js(&page, read), want, "{attrs}");
    }
}

#[test]
fn stroke_dash_inherits_from_the_group() {
    let page = "<!doctype html><svg><g stroke-dasharray='6 3' stroke-dashoffset='2'><circle r=20 cx=30 cy=30 stroke=black /></g></svg>";
    assert_eq!(js(page, "var cs = getComputedStyle(document.querySelector('circle')); cs.strokeDasharray + '|' + cs.strokeDashoffset"), "6px, 3px|2px");
}
