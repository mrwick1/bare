//! A page with an observer or a media query in each of many rows goes on, as in Chrome.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};

#[test]
fn each_of_many_rows_can_have_its_observers() {
    let doc = bare_html::tree::parse("<!doctype html><body><p id=p></p></body>");
    let mut b = Browser::new(doc, BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    for make in ["matchMedia('(min-width:' + i + 'px)')", "new MutationObserver(() => {})", "new ResizeObserver(() => {})", "new IntersectionObserver(() => {})"] {
        let v = b.run_script(&format!("var keep = []; for (let i = 0; i < 5000; i++) {{ const o = {make}; o.observe ? o.observe(p, {{ childList: true }}) : o.addEventListener('change', () => {{}}); keep.push(o); }} keep.length"));
        match v {
            Ok(v) => assert_eq!(b.it.display(v), "5000", "{make}"),
            Err(e) => panic!("{make}: {e:?}"),
        }
    }
}
