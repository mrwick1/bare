//! A child page that holds iframes itself: its scripts run, its frames load, and `top` is the top page. `browser_child_tests.rs` has the
//! limit of the depth and the messages of a grandchild.

use crate::browser_loader::*;
use crate::browser_session::*;
use crate::resources::test_server::{Reply, Server, serve};
use std::time::Duration;

/// Load `page` at `/` until it settles. `/mid` is a page with an iframe, `/leaf` tells the top page who it sees. Gives what the pages logged.
fn log_of(page: &'static str) -> String {
    load(page).0
}

fn load(page: &'static str) -> (String, Server) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let srv = serve(move |path| match path {
            "/" => Reply::new(200, Some("text/html"), format!("<!doctype html><script>localStorage.log = ''; var log = t => localStorage.log += t + ';'; onmessage = e => log(e.data); onload = () => log('load')</script>{page}")),
            "/mid" => Reply::new(200, Some("text/html"), "<iframe src=/leaf></iframe><script>localStorage.log += 'mid ' + (top === parent) + ' ' + (top !== window) + ';'</script>"),
            "/leaf" => Reply::new(200, Some("text/html"), "<script>localStorage.log += 'leaf ' + (top === parent) + ' ' + (top !== window) + ';'; top.postMessage('hi', '*')</script>"),
            "/self" => Reply::new(200, Some("text/html"), "<iframe src=/self></iframe><iframe src='/self#x'></iframe>"),
            "/ping" => Reply::new(200, Some("text/html"), "<iframe src=/pong></iframe>"),
            "/pong" => Reply::new(200, Some("text/html"), "<iframe srcdoc='<iframe src=/ping></iframe>'></iframe>"),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut c = SessionConfig::new(&srv.url("/"));
        c.virtual_clock = true;
        c.page.quiet = Duration::from_millis(100);
        let mut s = Session::new(c);
        let r = s.run();
        assert_eq!(r.stop, SessionStop::Page(Stop::Settled), "{r:?}");
        (s.storage().get_item(false, &srv.url(""), "log").unwrap_or_default(), srv)
    }).unwrap().join().unwrap()
}

#[test]
fn a_frame_in_a_frame_loads_before_the_page() {
    let log = log_of("<iframe src=/mid></iframe>");
    assert!(log.starts_with("mid true true;leaf false true;") && log.contains("hi;") && log.contains("load;"), "{log}");
}

#[test]
fn a_frame_that_a_script_adds_to_a_frame_loads() {
    let log = log_of("<iframe srcdoc=\"<script>var f = document.createElement('iframe'); f.src = '/mid'; document.body.append(f)</script>\"></iframe>");
    assert!(log.contains("mid false true;leaf false true;") && log.contains("hi;"), "{log}");
}

#[test]
fn top_of_a_page_with_an_iframe_is_its_window_and_stays() {
    let log = log_of("<iframe name=top id=top srcdoc=x></iframe><script>try { top = 1 } catch (e) {} log([top === window, parent === window, 'top' in window, Object.getOwnPropertyDescriptor(window, 'top').configurable, delete window.top])</script>");
    assert!(log.starts_with("true,true,true,false,false;"), "{log}");
}

#[test]
fn a_frame_that_only_holds_frames_loads() {
    let log = log_of("<iframe onload=\"log('frame')\" srcdoc=\"<iframe srcdoc='<iframe src=/leaf></iframe>'></iframe>\"></iframe>");
    assert_eq!(log, "leaf false true;hi;frame;load;");
}

#[test]
fn a_page_holds_itself_once() {
    // The counts of Chrome: the page, and each of its two frames of the same URL. Their frames stay empty.
    let (log, srv) = load("<iframe src=/self></iframe>");
    assert_eq!((log.as_str(), srv.hits("/self")), ("load;", 3));
    let (log, srv) = load("<iframe src=/ping></iframe>");
    assert_eq!((log.as_str(), srv.hits("/ping"), srv.hits("/pong")), ("load;", 2, 2));
}
