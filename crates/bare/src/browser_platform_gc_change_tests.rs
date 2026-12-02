//! A `change` listener that frees other media query lists during a viewport change: the lists that died get no event, and the
//! change does not panic.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn a_list_freed_by_an_earlier_change_listener_is_skipped() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let page = "<!doctype html><html><head></head><body></body></html>";
        let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        b.set_document_url("https://example.test/").unwrap();
        // The first listener to run removes every listener and drops the lists, then allocates until the collector runs.
        b.run_script("var fired = 0, lists = []; (function () { for (var i = 0; i < 20; i++) { var m = matchMedia('(max-width: 600px)'); var h = function () { fired++; for (var p of lists) p[0].removeEventListener('change', p[1]); lists = []; var a = []; for (var j = 0; j < 300000; j++) a.push({j: j}); }; m.addEventListener('change', h); lists.push([m, h]); } })()").unwrap();
        b.set_viewport(400.0, 800.0).unwrap();
        let fired = b.run_script("fired").unwrap();
        assert_eq!(b.it.display(fired), "1");
    }).unwrap().join().unwrap();
}
