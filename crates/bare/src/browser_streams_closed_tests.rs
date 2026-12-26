//! `ReadableStreamDefaultReader.closed`, for a stream made by script (`browser_streams.rs`) and for a response body
//! (`browser_fetch.rs`). Plane reads it on load and got `NotSupportedError`.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

/// Run `src`, then the microtasks. Gives `out.join('|')`. `W(name, promise)` logs how a promise settles. `out` also gets each
/// `unhandledrejection`.
fn go(src: &'static str) -> String {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
            let setup = "var out = []; addEventListener('unhandledrejection', function (e) { out.push('unhandled:' + e.reason); });
                function W(n, p) { p.then(function (v) { out.push(n + ':ok:' + v); }, function (e) { out.push(n + ':err:' + (e && e.name || e)); }); }
                function S(o) { return new ReadableStream(Object.assign({ start: function (c) { globalThis.c = c; } }, o)); } 0";
            for x in [setup, src] {
                let r = b.run_script(x);
                assert!(r.is_ok(), "{r:?}: {x}");
                b.drain().unwrap();
            }
            let v = b.run_script("out.join('|')").unwrap();
            b.it.display(v)
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn closed_is_one_promise_that_resolves_before_the_pending_reads() {
    assert_eq!(go("var r = S().getReader(); out.push(r.closed instanceof Promise, r.closed === r.closed); W('closed', r.closed); W('read', r.read().then(function (x) { return x.done; })); c.close();"), "true|true|closed:ok:undefined|read:ok:true");
    // The queue must be empty first.
    assert_eq!(go("var r = S().getReader(); c.enqueue(1); c.close(); W('closed', r.closed); Promise.resolve().then(function () { out.push('waits'); return r.read(); });"), "waits|closed:ok:undefined");
    // Read for the first time after the end.
    assert_eq!(go("var r = S().getReader(); c.close(); W('closed', r.closed);"), "closed:ok:undefined");
    assert_eq!(go("var r = S().getReader(); W('closed', r.closed); r.cancel('x');"), "closed:ok:undefined");
}

#[test]
fn closed_rejects_with_the_error_of_the_stream() {
    assert_eq!(go("var r = S().getReader(); W('closed', r.closed); c.error('boom');"), "closed:err:boom");
    assert_eq!(go("var r = S().getReader(); c.error('boom'); W('closed', r.closed);"), "closed:err:boom");
}

#[test]
fn closed_rejects_after_release() {
    assert_eq!(go("var r = S().getReader(), p = r.closed; W('closed', p); r.releaseLock(); out.push(p === r.closed);"), "true|closed:err:TypeError");
    assert_eq!(go("var r = S().getReader(); r.releaseLock(); W('closed', r.closed);"), "closed:err:TypeError");
    // A promise that is settled stays. The reader gets a new one.
    assert_eq!(go("var r = S().getReader(), p = r.closed; c.close(); r.releaseLock(); out.push(p === r.closed); W('old', p); W('new', r.closed);"), "false|old:ok:undefined|new:err:TypeError");
}

#[test]
fn a_rejected_closed_is_not_an_unhandled_rejection() {
    assert_eq!(go("var r = S().getReader(); r.closed; c.error('boom');"), "");
    assert_eq!(go("var r = S().getReader(); c.error('boom'); r.closed;"), "");
    assert_eq!(go("var r = S().getReader(); r.closed; r.releaseLock();"), "");
    assert_eq!(go("var r = new Response('x').body.getReader(); r.closed; r.releaseLock(); r.closed;"), "");
}

#[test]
fn closed_of_a_response_body() {
    let body = "var s = new Response('x').body, r = s.getReader(); out.push(r.closed instanceof Promise, r.closed === r.closed); W('closed', r.closed);";
    let run = |tail: &str| go(Box::leak(format!("{body}{tail}").into_boxed_str()));
    assert_eq!(run(""), "true|true", "bytes wait: the promise is pending");
    assert_eq!(run("W('read', r.read().then(function (x) { return x.value.length; }));"), "true|true|closed:ok:undefined|read:ok:1");
    assert_eq!(run("r.cancel();"), "true|true|closed:ok:undefined");
    assert_eq!(run("r.releaseLock();"), "true|true|closed:err:TypeError");
    assert_eq!(run("r.read().then(function () { r.releaseLock(); W('new', r.closed); W('next', s.getReader().closed); });"), "true|true|closed:ok:undefined|new:err:TypeError|next:ok:undefined");
}

#[test]
fn a_wrong_this_gives_a_rejected_promise() {
    assert_eq!(go("var g = Object.getOwnPropertyDescriptor(ReadableStreamDefaultReader.prototype, 'closed').get; W('closed', g.call({}));"), "closed:err:TypeError");
}

#[test]
fn closed_lives_through_a_collection() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
            b.run_script("var out = 'no', c; (function () { var r = new ReadableStream({ start: function (x) { c = x; } }).getReader(); r.closed.then(function () { out = 'closed'; }); })(); 0").unwrap();
            b.drain().unwrap();
            b.collect(&[]).unwrap();
            b.run_script("c.close(); 0").unwrap();
            b.drain().unwrap();
            let v = b.run_script("out").unwrap();
            assert_eq!(b.it.display(v), "closed");
        })
        .unwrap()
        .join()
        .unwrap();
}
