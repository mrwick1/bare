//! Tests of the `about:blank` document and of the opaque origin (`docs/internal/design-opaque-documents.md`, PR a). Every server is a loopback
//! server of this process. Each test runs on a big stack.

use crate::browser_doc_url::{doc_url, is_opaque};
use crate::browser_fetch_tests::{big, reply, serve, Srv};
use crate::browser_navigation_url::parse_any;
use crate::browser_loader::Input;
use crate::browser_session::*;
use crate::resources::test_server::{Reply, serve as serve_pages};
use std::time::Duration;

fn cfg(url: &str) -> SessionConfig {
    let mut c = SessionConfig::new(url);
    c.virtual_clock = true;
    c.page.quiet = Duration::from_millis(100);
    c
}

fn blank() -> Session {
    let mut s = Session::new(cfg("about:blank"));
    assert_eq!(s.run().stop, SessionStop::Page(crate::Stop::Settled));
    s
}

/// The text of `src` in the page of `s`.
fn js(s: &mut Session, src: &str) -> String {
    s.browser().expect("a document").script_text(src).expect("the script ran").1
}

/// The error name that `src` (an expression) throws, or `ok`.
fn error_of(s: &mut Session, expr: &str) -> String {
    js(s, &format!("try {{ {expr}; 'ok' }} catch (e) {{ e.name }}"))
}

#[test]
fn the_blank_document_shows_its_url_and_an_opaque_origin() {
    big(|| {
        let mut s = blank();
        assert_eq!(js(&mut s, "location.href"), "about:blank");
        assert_eq!(js(&mut s, "document.URL"), "about:blank");
        assert_eq!(js(&mut s, "document.baseURI"), "about:blank");
        assert_eq!(js(&mut s, "location.origin"), "null");
        assert_eq!(js(&mut s, "self.origin"), "null");
        assert_eq!(js(&mut s, "document.body.children.length + ':' + document.body.textContent"), "0:");
        assert_eq!(js(&mut s, "location.protocol + '|' + location.pathname"), "about:|blank");
    });
}

#[test]
fn the_blank_url_keeps_its_fragment_and_the_document_is_still_blank() {
    big(|| {
        let mut s = Session::new(cfg("about:blank#top"));
        assert_eq!(s.run().stop, SessionStop::Page(crate::Stop::Settled));
        assert_eq!(js(&mut s, "location.href + '|' + location.hash"), "about:blank#top|#top");
        assert_eq!(js(&mut s, "location.hash = 'next'; location.href"), "about:blank#next");
    });
}

#[test]
fn storage_cookie_indexeddb_caches_and_channels_refuse_an_opaque_origin() {
    big(|| {
        let mut s = blank();
        assert_eq!(error_of(&mut s, "localStorage.getItem('a')"), "SecurityError");
        assert_eq!(error_of(&mut s, "window.localStorage"), "SecurityError");
        assert_eq!(error_of(&mut s, "sessionStorage.setItem('a', 'b')"), "SecurityError");
        assert_eq!(error_of(&mut s, "document.cookie"), "SecurityError");
        assert_eq!(error_of(&mut s, "document.cookie = 'a=b'"), "SecurityError");
        assert_eq!(error_of(&mut s, "indexedDB.open('db')"), "SecurityError");
        assert_eq!(error_of(&mut s, "new BroadcastChannel('c')"), "SecurityError");
        js(&mut s, "caches.open('c').then(() => { window.cache = 'opened' }, e => { window.cache = e.name })");
        s.resume(&[]);
        assert_eq!(js(&mut s, "window.cache"), "SecurityError");
        // Nothing was written, in memory or for the profile.
        let st = s.storage().export();
        let kept = |o: &str| o == "null";
        assert!(!st.local.iter().any(|(o, _)| kept(o)) && !st.session.iter().any(|(o, _)| kept(o)), "no item under \"null\"");
        assert!(!st.caches.iter().any(|c| kept(&c.0)), "no cache under \"null\"");
        assert!(!st.permissions.iter().any(|p| kept(&p.0)), "no permission under \"null\"");
        assert!(st.cookies.is_empty());
    });
}

#[test]
fn push_state_in_the_blank_document_takes_a_fragment_and_refuses_any_other_document() {
    big(|| {
        let mut s = blank();
        assert_eq!(js(&mut s, "history.pushState(null, '', '#a'); location.href"), "about:blank#a");
        assert_eq!(error_of(&mut s, "history.pushState(null, '', 'about:blank')"), "SecurityError");
        assert_eq!(error_of(&mut s, "history.pushState(null, '', 'https://a.test/')"), "SecurityError");
        assert_eq!(error_of(&mut s, "history.replaceState(null, '', 'x.html')"), "SecurityError");
        assert_eq!(js(&mut s, "location.href"), "about:blank#a");
    });
}

#[test]
fn no_permission_is_kept_for_an_opaque_origin() {
    let s = crate::browser_navigation::WebStorage::default();
    assert!(!s.set_permission("null", "notifications", Some(crate::browser_navigation::Permission::Granted)));
    assert_eq!(s.permission("null", "notifications"), None);
    assert!(s.set_permission("https://a.test", "notifications", Some(crate::browser_navigation::Permission::Granted)));
}

#[test]
fn an_opaque_origin_is_the_same_as_no_origin_and_an_http_origin_is_the_same_as_itself() {
    let (a, b) = (parse_any("about:blank", None).unwrap(), parse_any("about:blank", None).unwrap());
    assert!(a.opaque() && b.opaque());
    assert!(!a.same_origin(&b), "two opaque documents are two origins");
    assert!(!a.same_origin(&a), "an opaque origin equals nothing, not even itself");
    let (h1, h2) = (parse_any("https://a.test/x", None).unwrap(), parse_any("https://a.test/y?q", None).unwrap());
    assert!(!h1.opaque() && h1.same_origin(&h2));
    assert!(!h1.same_origin(&parse_any("https://b.test/", None).unwrap()));
    assert!(!h1.same_origin(&a));
}

#[test]
fn the_opaque_base_is_found_by_its_host_and_the_other_urls_are_not() {
    assert!(is_opaque(&doc_url("about:blank").unwrap()));
    assert!(is_opaque(&doc_url("ABOUT:blank#x").unwrap()));
    assert!(!is_opaque(&doc_url("http://127.0.0.1:1/a#b").unwrap()));
    assert!(doc_url("about:blank?x").is_err() && doc_url("about:srcdoc").is_err() && doc_url("data:text/html,x").is_err());
}

#[test]
fn a_script_fills_the_blank_document_and_a_click_works() {
    big(|| {
        let mut s = blank();
        js(&mut s, "document.body.innerHTML = '<button id=go>go</button><p id=out>none</p>'; document.getElementById('go').addEventListener('click', function () { document.getElementById('out').textContent = 'clicked' })");
        let r = s.resume(&[Input::Click("#go")]);
        assert_eq!(r.stop, SessionStop::Page(crate::Stop::Settled), "{r:?}");
        assert_eq!(js(&mut s, "document.getElementById('out').textContent"), "clicked");
        js(&mut s, "document.open(); document.write('<h1 id=w>written</h1>'); document.close()");
        assert_eq!(js(&mut s, "document.getElementById('w').textContent"), "written");
    });
}

#[test]
fn a_style_sheet_in_the_blank_document_applies() {
    big(|| {
        let mut s = blank();
        js(&mut s, "document.head.innerHTML = '<style>#a::before{content:\"X\"} #a{color:red}</style>'; document.body.innerHTML = '<div id=a>y</div>'");
        s.resume(&[]);
        assert_eq!(js(&mut s, "getComputedStyle(document.getElementById('a'), '::before').content"), "\"X\"");
        assert_eq!(js(&mut s, "getComputedStyle(document.getElementById('a')).color"), "rgb(255, 0, 0)");
    });
}

#[test]
fn goto_the_blank_document_from_a_page_and_back_restores_the_page() {
    big(|| {
        let srv = serve_pages(|path| match path {
            "/" => Reply::new(200, Some("text/html"), "<p id=m>first</p>"),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut s = Session::new(cfg(&srv.url("/")));
        s.run();
        assert_eq!(js(&mut s, "document.getElementById('m').textContent"), "first");
        let r = s.navigate(Some("about:blank"));
        assert_eq!(r.stop, SessionStop::Page(crate::Stop::Settled), "{r:?}");
        assert_eq!(js(&mut s, "location.href + '|' + document.body.children.length"), "about:blank|0");
        assert_eq!(srv.hits("/"), 1, "the blank document asks for nothing");
        let _ = s.browser().unwrap().history_go(-1);
        let r = s.resume(&[]);
        assert_eq!(r.stop, SessionStop::Page(crate::Stop::Settled), "{r:?}");
        assert_eq!(js(&mut s, "document.getElementById('m').textContent"), "first");
        assert_eq!(js(&mut s, "location.origin"), srv.url("").trim_end_matches('/'));
    });
}

/// A server that allows any origin and records what it gets.
fn echo() -> Srv {
    serve(|_| reply(200, &[("Content-Type", "text/plain"), ("Access-Control-Allow-Origin", "*")], b"hi"))
}

#[test]
fn a_request_of_the_blank_document_sends_origin_null_no_referer_and_never_the_base() {
    big(|| {
        let srv = echo();
        let mut s = blank();
        js(&mut s, &format!("fetch('http://127.0.0.1:{0}/a').then(r => r.text()).then(t => {{ window.got = t }}, e => {{ window.got = 'err:' + e }});
            var x = new XMLHttpRequest(); x.open('GET', 'http://127.0.0.1:{0}/x'); x.onload = () => {{ window.xhr = x.responseText }}; x.send();
            fetch('http://127.0.0.1:{0}/p', {{ method: 'POST', body: 'b' }}).catch(() => {{}});
            var sc = document.createElement('script'); sc.src = 'http://127.0.0.1:{0}/s.js'; document.head.appendChild(sc);", srv.port));
        for _ in 0..5 {
            s.resume(&[]);
        }
        assert_eq!(js(&mut s, "window.got + '|' + window.xhr"), "hi|hi");
        let recs = srv.recs();
        assert!(recs.len() >= 4, "{recs:?}");
        for r in &recs {
            // A script is no CORS request: it carries no `Origin`.
            let cors = r.path != "/s.js";
            assert_eq!(r.header("origin"), if cors { vec!["null"] } else { Vec::<&str>::new() }, "{} {}", r.method, r.path);
            assert!(r.header("referer").is_empty(), "no Referer: {}", r.path);
            assert!(!r.head.contains("opaque.invalid"), "the base is on the wire: {}", r.head);
            if r.path == "/s.js" {
                assert_eq!(r.header("sec-fetch-site"), ["cross-site"]);
            }
        }
        let get = recs.iter().find(|r| r.path == "/a").expect("the fetch");
        assert_eq!(get.header("sec-fetch-site"), ["cross-site"]);
    });
}

#[test]
fn a_relative_reference_of_the_blank_document_goes_nowhere() {
    big(|| {
        let srv = echo();
        let mut s = blank();
        js(&mut s, "window.out = []; fetch('x.js').catch(e => out.push('fetch:' + e.name)); var q = new XMLHttpRequest(); q.open('GET', '/y'); q.onerror = () => out.push('xhr'); q.send();");
        js(&mut s, "document.body.innerHTML = '<img src=\"i.png\"><script src=\"x.js\"></script>'; document.head.innerHTML = '<link rel=stylesheet href=\"s.css\">'");
        for _ in 0..3 {
            s.resume(&[]);
        }
        assert_eq!(js(&mut s, "out.join()"), "fetch:TypeError,xhr");
        assert_eq!(js(&mut s, "(function () { try { return new URL('x', location.href).href } catch (e) { return e.name } })()"), "TypeError");
        assert_eq!(js(&mut s, "(function () { try { location.assign('z.html'); return 'ok' } catch (e) { return e.name } })()"), "SyntaxError");
        assert!(srv.recs().is_empty());
    });
}

#[test]
fn the_client_refuses_the_opaque_host_before_any_lookup() {
    let url = doc_url("about:blank").unwrap().join("/x.js").unwrap();
    let mut c = bare_net::http::Client::new();
    let err = c.send_once(&bare_net::http::Request::get(&url), 1000).err().expect("refused");
    assert_eq!(bare_net::cause::describe(&*err).split(':').next(), Some("blocked"));
}

#[test]
fn an_http_page_still_sends_its_own_origin_and_referer() {
    big(|| {
        let api = echo();
        let page = serve_pages({
            let port = api.port;
            move |path| match path {
                "/" => Reply::new(200, Some("text/html"), format!("<script>fetch('http://127.0.0.1:{port}/a').then(r => r.text()).then(t => {{ window.got = t }})</script>")),
                _ => Reply::new(404, Some("text/plain"), "no"),
            }
        });
        let mut s = Session::new(cfg(&page.url("/")));
        s.run();
        for _ in 0..3 {
            s.resume(&[]);
        }
        assert_eq!(js(&mut s, "window.got"), "hi");
        let r = api.recs().into_iter().find(|r| r.path == "/a").expect("the fetch");
        let origin = page.url("").trim_end_matches('/').to_string();
        assert_eq!(r.header("origin"), [origin.clone()]);
        assert_eq!(r.header("referer"), [format!("{origin}/")]);
        assert_eq!(js(&mut s, "location.origin"), origin);
        assert_eq!(js(&mut s, "localStorage.setItem('k', 'v'); localStorage.getItem('k')"), "v");
        assert_eq!(js(&mut s, "document.cookie = 'a=b'; document.cookie"), "a=b");
    });
}
