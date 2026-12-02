//! Mocked requests (`bare_net::routes`) seen from the page: one rule on the client of the session answers `fetch`, XHR, a script and an
//! iframe, and fails a request the way a real failure does. The documents come from a loopback server of this process; a mocked URL
//! on that server is never asked for (`hits` stays 0). Each test runs on a big stack.

use crate::browser_loader::*;
use crate::browser_session::*;
use crate::js_limits::EvalLimits;
use crate::resources::test_server::{Reply, Server, serve};
use bare_net::http::Client;
use bare_net::routes::{Action, Body, Fail, Routes, Spec};
use std::sync::Arc;
use std::time::Duration;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn html(body: &str) -> Reply {
    Reply::new(200, Some("text/html; charset=utf-8"), body)
}

fn server(page: &'static str) -> Server {
    serve(move |path| if path == "/" { html(page) } else { Reply::new(404, Some("text/plain"), "not mocked") })
}

fn session(url: String, routes: &Arc<Routes>) -> Session {
    let mut c = SessionConfig::new(&url);
    c.virtual_clock = true;
    c.eval = EvalLimits { max_steps: 5_000_000, ..Default::default() };
    c.page.quiet = Duration::from_millis(100);
    let routes = routes.clone();
    c.client = Box::new(move || {
        let mut client = Client::new();
        client.use_routes(routes.clone());
        client
    });
    Session::new(c)
}

fn rule(url: &str, action: Action) -> Spec {
    Spec { url: url.into(), method: None, action, times: None }
}

fn text(status: u16, content_type: &str, body: &str) -> Action {
    Action::Fulfill { status, headers: vec![("Content-Type".into(), content_type.into())], body: Body::Text(body.as_bytes().to_vec()) }
}

fn run(srv: &Server, routes: &Arc<Routes>) -> Session {
    let mut s = session(srv.url("/"), routes);
    let r = s.run();
    assert_eq!(r.stop, SessionStop::Page(Stop::Settled), "{r:?}");
    s
}

fn get(s: &Session, srv: &Server, key: &str) -> Option<String> {
    s.storage().get_item(false, &srv.url(""), key)
}

#[test]
fn a_mocked_500_shows_in_the_page_and_the_server_is_not_asked() {
    big(|| {
        let srv = server("<script>fetch('/api/items').then(function (r) { return r.text().then(function (t) { localStorage.setItem('r', r.status + ':' + r.ok + ':' + t) }) })</script>");
        let routes = Arc::new(Routes::default());
        routes.add(rule("**/api/items", text(500, "text/plain", "boom"))).unwrap();
        let s = run(&srv, &routes);
        assert_eq!(get(&s, &srv, "r").as_deref(), Some("500:false:boom"));
        assert_eq!(srv.hits("/api/items"), 0);
        assert_eq!(routes.list()[0].contains("hits=1"), true, "{:?}", routes.list());
    });
}

#[test]
fn an_aborted_fetch_rejects_with_a_type_error_and_an_aborted_xhr_fires_error() {
    big(|| {
        let srv = server("<script>fetch('/api/a').catch(function (e) { localStorage.setItem('f', e.name) });
            var x = new XMLHttpRequest(); x.open('GET', '/api/b'); x.onerror = function () { localStorage.setItem('x', 'error:' + x.status) }; x.send();</script>");
        let routes = Arc::new(Routes::default());
        routes.add(rule("**/api/a", Action::Abort(Fail::Refused))).unwrap();
        routes.add(rule("**/api/b", Action::Abort(Fail::Reset))).unwrap();
        let s = run(&srv, &routes);
        assert_eq!(get(&s, &srv, "f").as_deref(), Some("TypeError"));
        assert_eq!(get(&s, &srv, "x").as_deref(), Some("error:0"));
    });
}

#[test]
fn one_rule_answers_an_xhr_and_a_script() {
    big(|| {
        let srv = server("<script src='/lib.js'></script><script>var x = new XMLHttpRequest(); x.open('GET', '/api/y'); x.onload = function () { localStorage.setItem('x', x.status + ':' + x.responseText + ':' + x.getResponseHeader('x-mock')) }; x.send();</script>");
        let routes = Arc::new(Routes::default());
        routes.add(rule("**/lib.js", text(200, "application/javascript", "localStorage.setItem('lib', 'mocked script')"))).unwrap();
        routes.add(rule("**/api/y", Action::Fulfill { status: 201, headers: vec![("X-Mock".into(), "yes".into())], body: Body::Text(b"made".to_vec()) })).unwrap();
        let s = run(&srv, &routes);
        assert_eq!(get(&s, &srv, "lib").as_deref(), Some("mocked script"));
        assert_eq!(get(&s, &srv, "x").as_deref(), Some("201:made:yes"));
        assert_eq!(srv.hits("/lib.js") + srv.hits("/api/y"), 0);
    });
}

#[test]
fn an_iframe_is_covered_by_the_rules_of_the_session() {
    big(|| {
        let srv = server("<iframe src='/frame.html'></iframe>");
        let routes = Arc::new(Routes::default());
        routes.add(rule("**/frame.html", text(200, "text/html", "<script>fetch('/api/in-frame').then(function (r) { return r.text() }).then(function (t) { localStorage.setItem('frame', t) })</script>"))).unwrap();
        routes.add(rule("**/api/in-frame", text(200, "text/plain", "mocked in the frame"))).unwrap();
        let s = run(&srv, &routes);
        assert_eq!(get(&s, &srv, "frame").as_deref(), Some("mocked in the frame"));
        assert_eq!(srv.hits("/frame.html") + srv.hits("/api/in-frame"), 0);
    });
}

#[test]
fn a_cross_origin_post_with_a_json_body_gets_its_preflight_answered() {
    big(|| {
        // The API is on another origin (another port). Nothing answers there: a request that reaches it fails.
        let api = server("");
        let page = format!("<script>fetch('{}', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: '{{}}' }}).then(function (r) {{ return r.text() }}).then(function (t) {{ localStorage.setItem('cors', t) }}, function (e) {{ localStorage.setItem('cors', 'failed:' + e.message) }})</script>", api.url("/v1/items"));
        let page: &'static str = Box::leak(page.into_boxed_str());
        let srv = server(page);
        let routes = Arc::new(Routes::default());
        routes.add(Spec { method: Some("POST".into()), ..rule("**/v1/items", text(200, "application/json", "created")) }).unwrap();
        let s = run(&srv, &routes);
        assert_eq!(get(&s, &srv, "cors").as_deref(), Some("created"));
        assert_eq!(api.total(), 0, "neither the preflight nor the POST reached the server");
        assert_eq!(routes.list()[0].contains("hits=1"), true, "the preflight is not a hit: {:?}", routes.list());
    });
}
