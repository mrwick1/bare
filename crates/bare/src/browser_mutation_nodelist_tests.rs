//! `addedNodes` and `removedNodes` of a `MutationRecord` have `item`, as a `NodeList` has. The Outlook calendar in Teams calls
//! `record.removedNodes.item(0)`.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::js_limits::{EvalLimits, HeapLimits};

#[test]
fn record_node_lists_have_item() {
    let mut b = Browser::new(tree::parse("<!doctype html><body><div id=a><i></i></div></body>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let v = b
        .run_script(
            "var a = document.getElementById('a'), rs = [], o = new MutationObserver(function () {}); o.observe(a, { childList: true });
             a.replaceChild(document.createElement('b'), a.firstChild); rs = o.takeRecords();
             [rs[0].addedNodes.item(0).tagName, rs[0].removedNodes.item(0).tagName, rs[0].removedNodes.item(1), rs[0].removedNodes.length].join()",
        )
        .unwrap();
    assert_eq!(b.it.display(v), "B,I,,1");
}
