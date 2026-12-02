//! Tests of the `data:` document (`docs/internal/design-opaque-documents.md`, PR b). Every server is a loopback server of this process.
//! Each test runs on a big stack.

use crate::browser_fetch_tests::{big, reply, serve};
use crate::browser_session::*;
use std::time::Duration;

fn cfg(url: &str) -> SessionConfig {
    let mut c = SessionConfig::new(url);
    c.virtual_clock = true;
    c.page.quiet = Duration::from_millis(100);
    c
}

/// A session at `url` that has run.
fn open(url: &str) -> (Session, SessionStop) {
    let mut s = Session::new(cfg(url));
    let stop = s.run().stop;
    (s, stop)
}

/// A session at `url` that must settle.
fn page(url: &str) -> Session {
    let (s, stop) = open(url);
    assert_eq!(stop, SessionStop::Page(crate::Stop::Settled));
    s
}

fn js(s: &mut Session, src: &str) -> String {
    s.browser().expect("a document").script_text(src).expect("the script ran").1
}

/// The reason that the load of `url` failed.
fn refused(url: &str) -> String {
    match open(url).1 {
        SessionStop::LoadFailed(why) => why,
        other => panic!("the load did not fail: {other:?}"),
    }
}

#[test]
fn a_data_page_with_spaces_quotes_and_a_fragment_opens_and_shows_its_url() {
    big(|| {
        let url = "data:text/html,<p id=a title=\"q 'r'\">two words</p> <b>x</b>#frag";
        let mut s = page(url);
        assert_eq!(js(&mut s, "document.getElementById('a').textContent + '|' + document.getElementById('a').getAttribute('title')"), "two words|q 'r'");
        // The fragment is not part of the body. It stays in the URL.
        assert_eq!(js(&mut s, "document.body.textContent.includes('frag')"), "false");
        assert_eq!(js(&mut s, "location.href"), url);
        assert_eq!(js(&mut s, "document.URL"), url);
        assert_eq!(js(&mut s, "location.hash"), "#frag");
        assert_eq!(js(&mut s, "location.origin"), "null");
        assert_eq!(js(&mut s, "location.protocol"), "data:");
    });
}

#[test]
fn a_data_page_with_a_backslash_and_an_encoded_newline_runs_its_script() {
    big(|| {
        // The backslash of `\n` is a plain character of a `data:` URL, and `%0A` is a newline in the body.
        let mut s = page("data:text/html,<script>window.n = 'a\\nb'.split('\\n').length</script><pre id=p>l1%0Al2</pre>");
        assert_eq!(js(&mut s, "String(window.n)"), "2");
        assert_eq!(js(&mut s, "JSON.stringify(document.getElementById('p').textContent)"), "\"l1\\nl2\"");
    });
}

#[test]
fn base64_charset_and_a_missing_type_are_read_as_the_processor_says() {
    big(|| {
        // `<p>hi é</p>` in base64, once as UTF-8.
        let mut s = page("data:text/html;charset=utf-8;base64,PHA+aGkgw6k8L3A+");
        assert_eq!(js(&mut s, "document.body.textContent"), "hi é");
        // The base64 flag is case-blind, and whitespace inside is dropped.
        let mut s = page("data:text/html;BASE64,PHA+aGkg w6k8L3A+");
        assert_eq!(js(&mut s, "document.querySelector('p') ? 'p' : 'none'"), "p");
        // Without a media type the page is plain text, shown as text: no element is made.
        let mut s = page("data:,<b>bold</b> %41");
        assert_eq!(js(&mut s, "document.querySelector('b') ? 'b' : 'none'"), "none");
        assert_eq!(js(&mut s, "document.body.textContent"), "<b>bold</b> A");
        // Only parameters: still plain text.
        let mut s = page("data:;charset=utf-8,x");
        assert_eq!(js(&mut s, "document.body.textContent"), "x");
        assert_eq!(js(&mut s, "location.href"), "data:;charset=utf-8,x");
    });
}

#[test]
fn a_bad_data_url_fails_with_a_plain_reason() {
    big(|| {
        assert!(refused("data:text/html;base64,@@@").contains("base64"), "invalid base64");
        assert!(refused("data:text/html").contains("comma"), "no comma");
        // A type that the browser does not show is a download, not a page.
        assert!(refused("data:application/zip,PK").contains("download"), "not displayable");
        let big_body = "a".repeat(1 << 20);
        assert!(refused(&format!("data:text/plain,{big_body}")).contains("too big"), "over max_url_bytes");
    });
}

#[test]
fn a_data_image_shows_as_an_image_document() {
    big(|| {
        let svg = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='4' height='3'><rect width='4' height='3'/></svg>";
        let mut s = page(svg);
        assert_eq!(js(&mut s, "document.images.length + ':' + document.images[0].src.slice(0, 18)"), "1:data:image/svg+xml");
        // 1x1 PNG.
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        let mut s = page(png);
        assert_eq!(js(&mut s, "document.images.length + ':' + document.images[0].src.slice(0, 15)"), "1:data:image/png;");
    });
}

#[test]
fn a_request_of_a_data_page_sends_origin_null_and_no_referer_and_cross_site_cookies() {
    big(|| {
        let srv = serve(|r| match r.path.as_str() {
            "/set" => reply(
                200,
                &[("Content-Type", "text/plain"), ("Access-Control-Allow-Origin", "null"), ("Access-Control-Allow-Credentials", "true"), ("Set-Cookie", "lax=1; Path=/; SameSite=Lax"), ("Set-Cookie", "none=1; Path=/; SameSite=None; Secure")],
                b"ok",
            ),
            _ => reply(200, &[("Content-Type", "text/plain"), ("Access-Control-Allow-Origin", "null"), ("Access-Control-Allow-Credentials", "true")], b"hi"),
        });
        let port = srv.port;
        let mut s = page(&format!("data:text/html,<script>fetch('http://127.0.0.1:{port}/set',{{credentials:'include'}}).then(r=>r.text()).then(()=>fetch('http://127.0.0.1:{port}/get',{{credentials:'include'}})).then(r=>r.text()).then(t=>{{window.got=t}},e=>{{window.got='err:'+e}})</script>"));
        for _ in 0..6 {
            s.resume(&[]);
        }
        assert_eq!(js(&mut s, "String(window.got)"), "hi");
        let recs = srv.recs();
        let get = recs.iter().find(|r| r.path == "/get").expect("the second request");
        assert_eq!(get.header("origin"), ["null"]);
        assert!(get.header("referer").is_empty(), "no Referer");
        assert_eq!(get.header("sec-fetch-site"), ["cross-site"]);
        let cookie = get.header("cookie").join(";");
        assert!(!cookie.contains("lax=1"), "a Lax cookie is not sent cross-site: {cookie}");
        assert!(cookie.contains("none=1"), "a SameSite=None cookie is sent: {cookie}");
        assert!(recs.iter().all(|r| !r.head.contains("opaque.invalid")), "the base is on the wire");
    });
}

#[test]
fn a_script_cannot_navigate_to_a_data_url() {
    big(|| {
        let mut s = page("data:text/html,<p>first</p>");
        let r = js(&mut s, "(function () { try { location.href = 'data:text/html,<p>second</p>'; return 'ok' } catch (e) { return e.name } })()");
        assert_ne!(r, "ok", "the assignment is refused");
        s.resume(&[]);
        assert_eq!(js(&mut s, "document.body.textContent"), "first");
    });
}

#[test]
fn a_relative_reference_of_a_data_page_goes_nowhere() {
    big(|| {
        let srv = serve(|_| reply(200, &[("Content-Type", "text/plain"), ("Access-Control-Allow-Origin", "*")], b"hi"));
        let mut s = page("data:text/html,<img src=i.png><script src=x.js></script><link rel=stylesheet href=s.css><p>x</p>");
        assert_eq!(js(&mut s, "(function () { try { return new URL('x', location.href).href } catch (e) { return e.name } })()"), "TypeError");
        assert!(srv.recs().is_empty());
    });
}

#[test]
fn storage_and_cookies_refuse_a_data_page() {
    big(|| {
        let mut s = page("data:text/html,<p>x</p>");
        for expr in ["localStorage.getItem('a')", "sessionStorage.getItem('a')", "document.cookie", "new BroadcastChannel('c')"] {
            assert_eq!(js(&mut s, &format!("try {{ {expr}; 'ok' }} catch (e) {{ e.name }}")), "SecurityError", "{expr}");
        }
    });
}
