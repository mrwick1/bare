//! `fetch` and XHR use the reply cache of the client (`Client::send_once_mode`), by the `cache` option of the Fetch Standard. A loopback
//! server counts the requests that reach it. The cache rules themselves are in `bare-net` (`http_fetch_cache_tests.rs`).

use crate::browser::*;
use crate::browser_fetch::*;
use crate::browser_fetch_tests::*;
use bare_net::http::Client;
use bare_net::routes::{Action, Body, Routes, Spec};
use std::sync::Arc;

const FRESH: &str = "max-age=3600";

fn cached(cache_control: &'static str) -> Srv {
    serve(move |r| match r.path.as_str() {
        p if p.starts_with("/login-") => reply(200, &[("Set-Cookie", &format!("sid={}; Path=/", &p[7..])), ("Cache-Control", "no-store")], b"in"),
        "/who" => {
            let who = r.header("cookie").first().cloned().unwrap_or_else(|| "nobody".into());
            reply(200, &[("Cache-Control", cache_control)], who.as_bytes())
        }
        _ => reply(200, &[("Cache-Control", cache_control), ("X-Custom", "yes"), ("Content-Type", "text/plain")], b"data"),
    })
}

fn hits(s: &Srv, path: &str) -> usize {
    s.recs().iter().filter(|r| r.path == path).count()
}

/// `n` fetches one after the other. Gives their bodies.
fn repeat(b: &mut Browser, n: usize, init: &str) -> String {
    let src = format!("var out = []; (function next(i) {{ if (i == {n}) return; return fetch('/c', {init}).then(function (r) {{ return r.text(); }}).then(function (t) {{ out.push(t); return next(i + 1); }}); }})(0);");
    go(b, &src)
}

#[test]
fn five_fetches_of_a_cacheable_url_make_one_request() {
    big(|| {
        let s = cached(FRESH);
        let mut b = at(s.port);
        assert_eq!(repeat(&mut b, 5, "{}"), "data|data|data|data|data");
        assert_eq!(hits(&s, "/c"), 1);
        // `force-cache` and an XHR of the same URL use the same stored reply.
        assert_eq!(repeat(&mut b, 2, "{cache: 'force-cache'}"), "data|data");
        let xhr = "var out = []; var x = new XMLHttpRequest(); x.open('GET', '/c'); x.onload = function () { out.push(x.status + x.responseText); }; x.send();";
        assert_eq!(go(&mut b, xhr), "200data");
        assert_eq!(hits(&s, "/c"), 1);
    });
}

#[test]
fn a_hit_keeps_status_url_and_headers() {
    big(|| {
        let s = cached(FRESH);
        let mut b = at(s.port);
        let src = "var out = []; fetch('/h').then(function () { return fetch('/h'); }).then(function (r) { out.push(r.status, r.ok, r.url, r.redirected, r.headers.get('x-custom'), r.headers.get('content-type')); });";
        assert_eq!(go(&mut b, src), format!("200|true|http://127.0.0.1:{}/h|false|yes|text/plain", s.port));
        assert_eq!(hits(&s, "/h"), 1);
    });
}

#[test]
fn the_modes_follow_the_fetch_standard() {
    big(|| {
        for (mode, requests) in [("default", 1), ("no-store", 3), ("reload", 3), ("no-cache", 3), ("force-cache", 1)] {
            let s = cached(FRESH);
            let mut b = at(s.port);
            assert_eq!(repeat(&mut b, 3, &format!("{{cache: '{mode}'}}")), "data|data|data");
            assert_eq!(hits(&s, "/c"), requests, "{mode}");
        }
        // `no-store` also keeps the reply out of the cache; `reload` puts it in.
        let s = cached(FRESH);
        let mut b = at(s.port);
        repeat(&mut b, 1, "{cache: 'no-store'}");
        repeat(&mut b, 1, "{}");
        repeat(&mut b, 1, "{cache: 'reload'}");
        repeat(&mut b, 2, "{}");
        assert_eq!(hits(&s, "/c"), 3);
    });
}

#[test]
fn only_if_cached_needs_same_origin_mode_and_never_calls_the_server() {
    big(|| {
        let s = cached(FRESH);
        let mut b = at(s.port);
        let src = "var out = []; fetch('/c', {cache: 'only-if-cached', mode: 'same-origin'}).catch(function (e) { out.push('miss:' + e.name); return fetch('/c'); }).then(function () { return fetch('/c', {cache: 'only-if-cached', mode: 'same-origin'}); }).then(function (r) { return r.text(); }).then(function (t) { out.push(t); });";
        assert_eq!(go(&mut b, src), "miss:TypeError|data");
        assert_eq!(hits(&s, "/c"), 1);
        assert_eq!(js(&mut b, "try { new Request('/c', {cache: 'only-if-cached'}); 'no error' } catch (e) { e.name }"), "TypeError");
        assert_eq!(js(&mut b, "new Request('/c', {cache: 'only-if-cached', mode: 'same-origin'}).url.length > 0"), "true");
    });
}

#[test]
fn replies_that_say_not_to_store_and_requests_with_credentials_go_to_the_network() {
    big(|| {
        for cc in ["no-store", "no-cache", "max-age=0", "private, no-store", "max-age=3600, no-cache"] {
            let s = cached(cc);
            let mut b = at(s.port);
            assert_eq!(repeat(&mut b, 3, "{}"), "data|data|data");
            assert_eq!(hits(&s, "/c"), 3, "{cc}");
        }
        // An `Authorization` header, `credentials: 'omit'` and a POST (which also removes the stored reply) are never served from the cache.
        let s = cached(FRESH);
        let mut b = at(s.port);
        repeat(&mut b, 1, "{}");
        repeat(&mut b, 1, "{headers: {authorization: 'x'}}");
        repeat(&mut b, 1, "{credentials: 'omit'}");
        assert_eq!(hits(&s, "/c"), 3);
        repeat(&mut b, 1, "{headers: {accept: 'text/plain'}}");
        assert_eq!(hits(&s, "/c"), 3);
        go(&mut b, "var out = []; fetch('/c', {method: 'POST', body: 'x'});");
        repeat(&mut b, 1, "{}");
        assert_eq!(hits(&s, "/c"), 5);
    });
}

#[test]
fn another_origin_uses_the_cache_and_checks_cors_on_every_reply() {
    big(|| {
        let api = serve(|_| reply(200, &[("Cache-Control", FRESH), ("Access-Control-Allow-Origin", "*")], b"api"));
        let page = serve(|_| ok("{}"));
        let mut b = at(page.port);
        let src = format!("var out = []; var u = 'http://127.0.0.1:{}/c'; fetch(u).then(function () {{ return fetch(u); }}).then(function (r) {{ return r.text(); }}).then(function (t) {{ out.push(t); }});", api.port);
        assert_eq!(go(&mut b, &src), "api");
        assert_eq!(hits(&api, "/c"), 1);
        // With credentials, `*` is no answer. The copy of the requests without them is not used, and the stored reply is checked too.
        let src = format!("var out = []; var u = 'http://127.0.0.1:{}/c', o = {{credentials: 'include'}}; fetch(u, o).catch(function () {{ out.push('blocked'); return fetch(u, o); }}).catch(function () {{ out.push('blocked'); }});", api.port);
        assert_eq!(go(&mut b, &src), "blocked|blocked");
        assert_eq!(hits(&api, "/c"), 2);
        // A no-cors request to the same URL is opaque, and a reply that it stored does not reach a cors request without the check.
        let src = format!("var out = []; var u = 'http://127.0.0.1:{}/c'; fetch(u, {{mode: 'no-cors'}}).then(function (r) {{ out.push(r.type); return fetch(u); }}).then(function (r) {{ out.push(r.type); }});", api.port);
        assert_eq!(go(&mut b, &src), "opaque|cors");
    });
}

#[test]
fn a_rule_of_the_agent_wins_over_the_cache() {
    big(|| {
        let s = cached(FRESH);
        let routes = Arc::new(Routes::default());
        let mut client = Client::new();
        client.use_routes(routes.clone());
        let mut b = mk(Some(format!("http://127.0.0.1:{}/app/", s.port)), FetchLimits::default());
        b.configure_fetch(FetchConfig { base_url: Some(format!("http://127.0.0.1:{}/app/", s.port)), client, limits: FetchLimits::default() }).unwrap();
        assert_eq!(repeat(&mut b, 2, "{}"), "data|data");
        routes.add(Spec { url: "**/c".into(), method: None, action: Action::Fulfill { status: 200, headers: vec![], body: Body::Text(b"mock".to_vec()) }, times: None }).unwrap();
        assert_eq!(repeat(&mut b, 1, "{}"), "mock");
        assert_eq!(hits(&s, "/c"), 1);
    });
}

#[test]
fn two_sessions_with_other_cookies_do_not_see_each_others_data() {
    big(|| {
        let s = cached(FRESH);
        let base = format!("http://127.0.0.1:{}/app/", s.port);
        let root = Client::new();
        let session = |name: &str| {
            let mut b = mk(Some(base.clone()), FetchLimits::default());
            b.configure_fetch(FetchConfig { base_url: Some(base.clone()), client: { let mut c = root.fork(); c.use_jar(Arc::new(std::sync::Mutex::new(bare_net::cookie::Jar::default()))); c }, limits: FetchLimits::default() }).unwrap();
            assert_eq!(go(&mut b, &format!("var out = []; fetch('/login-{name}').then(function (r) {{ out.push(r.status); }});")), "200");
            b
        };
        let (mut a, mut c) = (session("a"), session("b"));
        let who = "var out = []; fetch('/who').then(function (r) { return r.text(); }).then(function (t) { out.push(t); });";
        assert_eq!(go(&mut a, who), "sid=a");
        assert_eq!(go(&mut a, who), "sid=a");
        assert_eq!(hits(&s, "/who"), 1);
        assert_eq!(go(&mut c, who), "sid=b");
        assert_eq!(hits(&s, "/who"), 2);
        assert_eq!(go(&mut a, who), "sid=a");
    });
}

#[test]
fn a_dropped_connection_in_the_body_is_an_error_and_is_not_stored() {
    big(|| {
        let n = std::sync::atomic::AtomicUsize::new(0);
        let s = serve(move |_| {
            if n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                let mut r = reply(200, &[("Cache-Control", FRESH)], &[b'x'; 100]);
                r.raw.truncate(r.raw.len() - 90);
                r.close = true;
                r
            } else {
                reply(200, &[("Cache-Control", FRESH)], b"whole")
            }
        });
        let mut b = at(s.port);
        let src = "var out = []; fetch('/c').then(function (r) { return r.text(); }).catch(function (e) { out.push('failed'); return fetch('/c').then(function (r) { return r.text(); }).then(function (t) { out.push(t); return fetch('/c'); }).then(function (r) { return r.text(); }).then(function (t) { out.push(t); }); });";
        assert_eq!(go(&mut b, src), "failed|whole|whole");
        assert_eq!(hits(&s, "/c"), 2);
    });
}
