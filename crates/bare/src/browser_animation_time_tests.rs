//! Tests of the writable `startTime` and `currentTime` of `Animation` (`shims/animation.js`).

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

#[test]
fn strict_code_can_set_start_time_and_current_time() {
    big(|| {
        let mut b = Browser::new(tree::parse("<body><p id=p>x</p></body>"), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        // An animation library sets both on the result of `animate` in strict code. A setter that is missing throws a TypeError.
        let v = b.run_script("(function () { 'use strict'; var a = document.getElementById('p').animate([{ opacity: 0 }, { opacity: 1 }], 100); a.startTime = 12; var s = a.startTime; a.currentTime = 5; a.startTime = null; return [s, a.startTime].join(); })()").expect("run");
        assert_eq!(b.it.display(v), "12,");
    });
}
