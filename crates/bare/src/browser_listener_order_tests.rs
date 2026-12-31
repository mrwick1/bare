//! A dispatch looks each listener up by its id, because a listener can remove or replace a later one. The lookup is a binary search, so the
//! list must stay in the order of the ids after each kind of change.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn a_dispatch_sees_removed_replaced_and_added_listeners() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut b = Browser::new(tree::parse("<!doctype html><body>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
            let v = b
                .run_script(
                    "var log = [], fs = [], t = new XMLHttpRequest();
                    function add(i) { fs[i] = function () { log.push(i) }; t.addEventListener('load', fs[i]) }
                    add(0);
                    t.addEventListener('load', function () {
                        t.removeEventListener('load', fs[0]); t.removeEventListener('load', fs[2]);
                        t.onload = function () { log.push('new') };
                        add(9);
                    }, { once: true });
                    t.addEventListener('other', function () { log.push('other') });
                    add(1); add(2);
                    t.onload = function () { log.push('old') };
                    add(3);
                    t.dispatchEvent(new Event('load')); log.push('|');
                    t.onload = null; t.onload = function () { log.push('last') };
                    t.dispatchEvent(new Event('load')); log.join()",
                )
                .expect("script");
            assert_eq!(b.it.display(v), "0,1,new,3,|,1,3,9,last");
        })
        .unwrap()
        .join()
        .unwrap();
}
