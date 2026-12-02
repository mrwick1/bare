//! Tests of the navigation rules of opaque documents (`docs/internal/design-opaque-documents.md`, section 7, PR c): who may start a navigation to
//! `about:blank`, `data:`, `file:` and http(s), and reload, back, forward and `pushState` over opaque entries. Every server is a loopback server
//! of this process. Each test runs on a big stack.

use crate::browser_fetch_tests::{big, reply, serve};
use crate::browser_loader::Input;
use crate::browser_session::*;
use crate::resources::test_server::{Reply, Server, serve as serve_pages};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn cfg(url: &str) -> SessionConfig {
    let mut c = SessionConfig::new(url);
    c.virtual_clock = true;
    c.page.quiet = Duration::from_millis(100);
    c
}

fn js(s: &mut Session, src: &str) -> String {
    s.browser().expect("a document").script_text(src).expect("the script ran").1
}

fn settled(r: SessionResult) {
    assert_eq!(r.stop, SessionStop::Page(crate::Stop::Settled), "{r:?}");
}

/// The page of a starter: a link, a form and a button, all aimed at `target`.
fn starter_html(target: &str) -> String {
    format!("<a id=l href='{target}'>l</a><form id=f action='{target}'><button id=b>go</button></form>")
}

/// A server with the starter page at `/` (aimed at the target in the cell) and a page at `/t`.
fn pages() -> (Server, Arc<Mutex<String>>) {
    let target = Arc::new(Mutex::new(String::new()));
    let t = target.clone();
    let srv = serve_pages(move |path| match path.split('?').next().unwrap_or("") {
        "/" => Reply::new(200, Some("text/html"), starter_html(&t.lock().unwrap())),
        "/t" => Reply::new(200, Some("text/html"), "<p>t</p>"),
        _ => Reply::new(404, Some("text/plain"), "no"),
    });
    (srv, target)
}

#[derive(Clone, Copy, Debug)]
enum Start {
    Http,
    Data,
    Blank,
}

#[derive(Clone, Copy, Debug)]
enum How {
    Script,
    Link,
    Form,
}

/// Open a document of kind `start` that holds the starter page for `target`.
fn open_start(start: Start, target: &str, srv: &Server) -> Session {
    let mut s = match start {
        Start::Http => Session::new(cfg(&srv.url("/"))),
        Start::Data => Session::new(cfg(&format!("data:text/html,{}", starter_html(target)))),
        Start::Blank => Session::new(cfg("about:blank")),
    };
    settled(s.run());
    if let Start::Blank = start {
        js(&mut s, &format!("document.body.innerHTML = \"{}\"", starter_html(target).replace('\'', "\\'").replace('"', "'")));
    }
    s
}

/// Start the navigation and let the session run it. Gives the location after it.
fn start_nav(s: &mut Session, how: How, target: &str) -> String {
    match how {
        How::Script => {
            js(s, &format!("try {{ location.href = '{target}' }} catch (e) {{}}"));
            settled(s.resume(&[]));
        }
        How::Link => settled(s.resume(&[Input::Click("#l")])),
        How::Form => settled(s.resume(&[Input::Click("#b")])),
    }
    js(s, "location.href")
}

#[test]
fn the_table_of_who_may_start_a_navigation_holds_for_every_starter_and_every_target() {
    big(|| {
        let (srv, cell) = pages();
        let http = srv.url("/t");
        for start in [Start::Http, Start::Data, Start::Blank] {
            for how in [How::Script, How::Link, How::Form] {
                for (target, lands) in [("about:blank", Some("about:blank")), ("data:text/html,<p>d</p>", None), ("file:///etc/hostname", None), (http.as_str(), Some(http.as_str()))] {
                    *cell.lock().unwrap() = target.to_string();
                    let mut s = open_start(start, target, &srv);
                    let before = js(&mut s, "location.href");
                    let after = start_nav(&mut s, how, target);
                    let why = format!("{start:?} {how:?} -> {target}: {before} -> {after}");
                    match lands {
                        // A form with GET adds `?` and the empty query to an http target, and none to the blank one.
                        Some(want) => assert!(after == want || after == format!("{want}?"), "{why}"),
                        None => assert_eq!(after, before, "refused: {why}"),
                    }
                }
            }
        }
    });
}

#[test]
fn a_redirect_to_data_about_or_file_does_not_navigate() {
    big(|| {
        for to in ["data:text/html,<p>d</p>", "about:blank", "file:///etc/hostname", "javascript:1"] {
            let srv = serve(move |r| if r.path == "/go" { reply(302, &[("Location", to)], b"") } else { reply(200, &[("Content-Type", "text/html")], b"<p>ok</p>") });
            let mut s = Session::new(cfg(&format!("http://127.0.0.1:{}/go", srv.port)));
            let stop = s.run().stop;
            assert!(matches!(stop, SessionStop::LoadFailed(_)), "{to}: {stop:?}");
        }
    });
}

#[test]
fn reload_of_a_data_page_builds_it_again_from_its_url_and_runs_its_scripts_again() {
    big(|| {
        let srv = serve(|_| reply(200, &[("Content-Type", "text/plain")], b"hi"));
        let port = srv.port;
        let url = format!("data:text/html,<p id=p>x</p><script>fetch('http://127.0.0.1:{port}/ping',{{mode:'no-cors'}})</script>");
        let mut s = Session::new(cfg(&url));
        settled(s.run());
        s.resume(&[]);
        js(&mut s, "document.getElementById('p').textContent = 'changed'; window.k = 1");
        settled(s.navigate(None));
        s.resume(&[]);
        assert_eq!(js(&mut s, "document.getElementById('p').textContent + '|' + typeof window.k"), "x|undefined", "the page is built again");
        assert_eq!(js(&mut s, "location.href"), url);
        assert_eq!(srv.recs().iter().filter(|r| r.path == "/ping").count(), 2, "the script ran twice");
    });
}

#[test]
fn back_and_forward_over_opaque_entries_build_each_page_again_with_no_request() {
    big(|| {
        let (srv, _) = pages();
        let mut s = Session::new(cfg(&srv.url("/t")));
        settled(s.run());
        settled(s.navigate(Some("data:text/html,<p id=p>data</p>")));
        settled(s.navigate(Some("about:blank")));
        let hits = srv.hits("/t");
        let text = |s: &mut Session| js(s, "location.protocol + document.body.textContent");
        assert_eq!(text(&mut s), "about:");
        for (delta, want) in [(-1, "data:data"), (-1, "http:t"), (1, "data:data"), (1, "about:")] {
            let _ = s.browser().unwrap().history_go(delta);
            settled(s.resume(&[]));
            assert_eq!(text(&mut s), want, "go({delta})");
        }
        assert_eq!(srv.hits("/t"), hits + 1, "only the http entry went to the network, once");
    });
}

#[test]
fn push_state_in_a_data_page_takes_a_fragment_and_refuses_any_other_url() {
    big(|| {
        let mut s = Session::new(cfg("data:text/html,<p>x</p>"));
        settled(s.run());
        let err = |s: &mut Session, u: &str| js(s, &format!("try {{ history.pushState(null, '', '{u}'); 'ok' }} catch (e) {{ e.name }}"));
        assert_eq!(err(&mut s, "#a"), "ok");
        assert_eq!(js(&mut s, "location.href"), "data:text/html,<p>x</p>#a");
        assert_eq!(err(&mut s, "x.html"), "SecurityError");
        assert_eq!(err(&mut s, "https://a.test/"), "SecurityError");
        assert_eq!(err(&mut s, "data:text/html,<p>y</p>"), "SecurityError");
    });
}

#[test]
fn an_address_bar_fragment_on_an_opaque_page_stays_in_the_document() {
    big(|| {
        for url in ["data:text/html,<p>x</p>", "about:blank"] {
            let mut s = Session::new(cfg(url));
            settled(s.run());
            js(&mut s, "window.k = 7");
            let same = s.browser().unwrap().navigate_same_document(&format!("{url}#top"));
            assert!(matches!(same, Ok(true)), "{url}: the same document");
            settled(s.resume(&[]));
            assert_eq!(js(&mut s, "window.k + '|' + location.hash"), "7|#top", "{url}");
            // Another document is not a fragment navigation.
            assert!(matches!(s.browser().unwrap().navigate_same_document("data:text/html,<p>y</p>#top"), Ok(false)), "{url}");
        }
    });
}

#[test]
fn a_post_form_in_a_data_page_does_not_load_the_data_url_again() {
    big(|| {
        let mut s = Session::new(cfg("data:text/html,<form method=post><button id=b>go</button></form><p id=p>x</p>"));
        settled(s.run());
        js(&mut s, "document.getElementById('p').textContent = 'changed'");
        settled(s.resume(&[Input::Click("#b")]));
        assert_eq!(js(&mut s, "document.getElementById('p').textContent"), "changed", "no new document");
    });
}
