//! Elements that share one style get their transitions from one comparison of the old and the new style (`motion_seen`).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
fn each_element_of_a_shared_style_starts_its_own_transitions() {
    let html = "<!doctype html><style>i{display:block;transition:all .2s;width:calc(100% - 9px);transform:translateZ(0)}.on i{color:red;width:calc(100% - 20px)}</style>\
        <body><i id=a></i><i id=b></i><i id=c></i><i id=d></i>";
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(&mut b, "var log = []; ['transitionrun', 'transitionend', 'transitioncancel'].forEach(t => document.addEventListener(t, e => e.propertyName.startsWith('border') || log.push(t.slice(10) + e.target.id + e.propertyName))); getComputedStyle(a).color");
    let mut log = |b: &mut Browser, change: &str, ms: f64| {
        js(b, &format!("{change}; getComputedStyle(a).color"));
        b.advance_time(ms, 100_000).unwrap();
        js(b, "var l = log.sort().join(' '); log = []; l")
    };
    // `calc()` and the transform have other numbers in each cascade, and the same value.
    assert_eq!(log(&mut b, "document.title = 'x'; document.body.id = 'y'", 50.0), "");
    // One of the four moves already when all change.
    assert_eq!(log(&mut b, "c.style.color = 'blue'", 50.0), "runccolor");
    let all = log(&mut b, "document.body.className = 'on'", 50.0);
    assert_eq!(all, "runacolor runawidth runbcolor runbwidth runcwidth rundcolor rundwidth");
    let ends = log(&mut b, "", 500.0);
    assert_eq!(ends, "endacolor endawidth endbcolor endbwidth endccolor endcwidth enddcolor enddwidth");
}
