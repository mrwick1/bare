//! Tests of the Blob byte count and the collection that a Blob loop asks for (`browser_web.rs`, `new_blob_s`). A script that makes Blobs faster
//! than the collector frees them used to end with `Limit("web-objects")`, because a collection runs only at an allocating op after the heap grows.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::eng_new::NewFault as Error;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser() -> Browser {
    let doc = tree::parse("<!doctype html><html><body></body></html>");
    let mut b = Browser::new(doc, BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(Error::Limit(l)) => format!("limit:{l:?}"),
        Err(Error::Unsupported(u)) => format!("unsupported:{}", u),
        Err(e) => format!("other:{e:?}"),
    }
}

fn pump(b: &mut Browser) {
    b.drain().unwrap();
    b.advance_time(500.0, 10_000).unwrap();
    b.drain().unwrap();
}

/// `b = new Blob([b, chunk])`, `n` times. The chunk has the bytes `i & 255` where `i` is the step, so a wrong copy shows.
fn grow(chunk: usize, n: usize) -> String {
    format!("var b = new Blob([]); for (var i = 0; i < {n}; i++) {{ var c = new Uint8Array({chunk}); c.fill(i & 255); b = new Blob([b, c]); }} b.size")
}

#[test]
fn a_small_growing_blob_keeps_every_byte() {
    big(|| {
        let mut b = browser();
        assert_eq!(js(&mut b, &grow(1024, 100)), "102400");
        js(&mut b, "var out; b.arrayBuffer().then(function (a) { var u = new Uint8Array(a), bad = 0; for (var i = 0; i < u.length; i++) if (u[i] !== ((i >> 10) & 255)) bad++; out = u.length + ',' + bad })");
        pump(&mut b);
        assert_eq!(js(&mut b, "out"), "102400,0");
    });
}

#[test]
fn slice_text_and_url_of_a_grown_blob_read_the_same_bytes() {
    big(|| {
        let mut b = browser();
        assert_eq!(js(&mut b, &grow(1024, 100)), "102400");
        js(&mut b, "var s = b.slice(1020, 1030), u = URL.createObjectURL(b), out; s.arrayBuffer().then(function (a) { b.text().then(function (t) { out = Array.from(new Uint8Array(a)).join('.') + '|' + t.length + '|' + u.slice(0, 5) + '|' + s.size }) })");
        pump(&mut b);
        assert_eq!(js(&mut b, "out"), "0.0.0.0.1.1.1.1.1.1|102400|blob:|10");
    });
}

#[test]
fn a_growing_blob_of_a_megabyte_does_not_end_the_page() {
    big(|| {
        let mut b = browser();
        // 1,000 steps of 1 KiB make 500 MiB of Blobs in all, and only the last one is live.
        assert_eq!(js(&mut b, &grow(1024, 1000)), "1024000");
        js(&mut b, "var out; b.arrayBuffer().then(function (a) { var u = new Uint8Array(a), bad = 0; for (var i = 0; i < u.length; i += 97) if (u[i] !== ((i >> 10) & 255)) bad++; out = u.length + ',' + bad })");
        pump(&mut b);
        assert_eq!(js(&mut b, "out"), "1024000,0");
    });
}

#[test]
fn big_chunks_that_nothing_keeps_do_not_end_the_page() {
    big(|| {
        let mut b = browser();
        assert_eq!(js(&mut b, &grow(65536, 100)), "6553600");
        assert_eq!(js(&mut b, "for (var i = 0; i < 600; i++) new Blob([new Uint8Array(1 << 20)]); 'made'"), "made");
    });
}

#[test]
fn blobs_that_the_script_keeps_still_end_at_the_limit() {
    big(|| {
        let mut b = browser();
        // 300 MiB are kept: the count is real, so a collection cannot free it, and the page ends as before.
        assert_eq!(js(&mut b, "var keep = []; for (var i = 0; i < 300; i++) keep.push(new Blob([new Uint8Array(1 << 20)])); keep.length"), "limit:Host(\"web-objects\")");
    });
}

#[test]
fn a_kept_blob_and_a_form_survive_the_collections_of_a_loop() {
    big(|| {
        let mut b = browser();
        js(&mut b, "var kept = new Blob(['kept']), fd = new FormData(); fd.append('f', new Blob(['in-form']), 'f.txt');");
        assert_eq!(js(&mut b, "for (var i = 0; i < 600; i++) new Blob([new Uint8Array(1 << 20)]); 'made'"), "made");
        js(&mut b, "var out = []; kept.text().then(function (t) { out.push(t) }); fd.get('f').text().then(function (t) { out.push(t) });");
        pump(&mut b);
        assert_eq!(js(&mut b, "out.sort().join()"), "in-form,kept");
    });
}
