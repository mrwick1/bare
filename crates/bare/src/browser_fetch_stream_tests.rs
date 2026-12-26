//! Tests of a `fetch` whose reply is a `text/event-stream`: the promise resolves at the headers and `response.body` gives each chunk
//! as it comes, while the connection stays open.

use crate::browser_eventsource_tests::live_server;
use crate::browser_xhr_tests::{browser, js, settle_for};
use std::time::{Duration, Instant};

/// Run `src` against `live_server` (the stream stays open for 10 s after its parts), pump until `finished` or 5 s, and give `out`
/// and the time it took.
fn run(parts: &'static [&'static str], src: &str) -> (String, Duration) {
    let port = live_server(parts, Duration::from_millis(50), Duration::from_secs(10));
    let mut b = browser(port);
    b.set_document_url(&format!("http://127.0.0.1:{port}/page.html")).unwrap();
    let start = Instant::now();
    let r = js(&mut b, &format!("var out = [], finished = false; {src}"));
    assert!(!["throw", "other", "unsupp", "limit"].iter().any(|p| r.starts_with(p)), "{r}");
    settle_for(&mut b, Duration::from_secs(5));
    (js(&mut b, "out.join('|')"), start.elapsed())
}

const READ: &str = "fetch('/live').then(function (r) {
        out.push(r.status, r.headers.get('content-type'));
        var rd = r.body.getReader(), text = '';
        function step(x) {
            if (x.done) { out.push('done'); finished = true; return; }
            text += String.fromCharCode.apply(null, x.value);
            if (text.indexOf('two') >= 0) { out.push(text.replace(/\\n/g, '+')); rd.cancel(); finished = true; return; }
            return rd.read().then(step);
        }
        return rd.read().then(step);
    }, function (e) { out.push('err:' + e.message); finished = true; });";

#[test]
fn the_body_gives_each_chunk_while_the_stream_is_open() {
    let (got, took) = run(&["data: one\n\n", "data: two\n\n"], READ);
    assert_eq!(got, "200|text/event-stream|data: one++data: two++");
    assert!(took < Duration::from_secs(3), "took {took:?}: the reply waited for the end of the stream");
}

#[test]
fn a_post_completes_while_a_fetch_stream_is_open() {
    let (got, took) = run(&["data: one\n\n"], "fetch('/live').then(function (r) {
            out.push(r.status);
            return fetch('/x', { method: 'POST', body: '{}' }).then(function (x) { return x.text(); }).then(function (t) { out.push(t); finished = true; });
        });");
    assert_eq!(got, "200|done");
    assert!(took < Duration::from_secs(3), "took {took:?}");
}

#[test]
fn text_of_a_stream_body_waits_for_more_and_bodyused_is_set() {
    let (got, _) = run(&["data: one\n\n"], "fetch('/live').then(function (r) {
            out.push(r.bodyUsed);
            r.text().then(function () { out.push('ended'); }, function () { out.push('failed'); });
            out.push(r.bodyUsed);
            setTimeout(function () { finished = true; }, 300);
        });");
    assert_eq!(got, "false|true");
}
