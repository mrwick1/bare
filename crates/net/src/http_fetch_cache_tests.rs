//! `Client::send_once_mode`: a `fetch` or XHR GET uses the reply cache that scripts and styles use, by the cache mode of the Fetch standard.
//! A loopback server counts the requests that reach it.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

type Reply = (Vec<u8>, bool);

/// A server on a free port. `handle(request, n)` gives the reply bytes and whether to close the connection (`n` counts from 0).
fn server(handle: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) -> (Url, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://127.0.0.1:{}/data", listener.local_addr().unwrap().port())).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, handle, count) = (seen.clone(), Arc::new(handle), Arc::new(AtomicUsize::new(0)));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (log, handle, count) = (log.clone(), handle.clone(), count.clone());
            std::thread::spawn(move || {
                let mut stream = stream;
                loop {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if stream.read(&mut byte).unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    let head = String::from_utf8_lossy(&head).into_owned();
                    let n = count.fetch_add(1, Ordering::SeqCst);
                    log.lock().unwrap().push(head.clone());
                    let (reply, close) = handle(&head, n);
                    let _ = stream.write_all(&reply);
                    if close {
                        return;
                    }
                }
            });
        }
    });
    (url, seen)
}

fn reply(headers: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len()).into_bytes()
}

/// A server that answers every request with the same reply.
fn fixed(headers: &'static str, body: &'static str) -> (Url, Arc<Mutex<Vec<String>>>) {
    server(move |_, _| (reply(headers, body), false))
}

const MAX: usize = 1 << 20;

fn ask(client: &mut Client, url: &Url, headers: &[(&str, &str)], mode: CacheMode) -> Result<Arc<Response>, Error> {
    let req = Request { method: Method::Get, url, headers, body: b"", cookies: Cookies::default() };
    client.send_once_mode(&req, MAX, |_| false, mode).map(|(r, _)| r)
}

fn text(r: Result<Arc<Response>, Error>) -> String {
    String::from_utf8_lossy(&r.unwrap().body).into_owned()
}

fn hits(seen: &Arc<Mutex<Vec<String>>>) -> usize {
    seen.lock().unwrap().len()
}

const FRESH: &str = "Cache-Control: public, max-age=3600\r\n";

#[test]
fn repeated_gets_use_one_request() {
    let (url, seen) = fixed(FRESH, "body");
    let mut c = Client::new();
    for _ in 0..5 {
        // The default `accept` and the `Sec-Fetch-*` headers of a fetch do not stop the cache.
        let r = ask(&mut c, &url, &[("accept", "*/*"), ("sec-fetch-mode", "cors")], CacheMode::Default);
        assert_eq!(text(r), "body");
    }
    assert_eq!(hits(&seen), 1);
}

#[test]
fn a_reply_with_no_max_age_is_never_used_without_asking() {
    // No heuristic freshness: no `max-age` means the next request goes to the server, also with a `Last-Modified`.
    for headers in ["", "Last-Modified: Wed, 01 Jan 2020 00:00:00 GMT\r\n", "Expires: Wed, 01 Jan 2099 00:00:00 GMT\r\n"] {
        let (url, seen) = server(move |_, _| (reply(headers, "x"), false));
        let mut c = Client::new();
        for _ in 0..3 {
            assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "x");
        }
        assert_eq!(hits(&seen), 3, "{headers}");
    }
}

#[test]
fn no_store_and_no_cache_and_vary_and_age_keep_a_reply_off_the_wire_cache() {
    let cases = [
        "Cache-Control: no-store, max-age=60\r\n",
        "Cache-Control: no-cache, max-age=60\r\n",
        "Cache-Control: max-age=0\r\n",
        "Cache-Control: max-age=60\r\nVary: Cookie\r\n",
        "Cache-Control: max-age=60\r\nVary: *\r\n",
        "Cache-Control: max-age=60\r\nVary: Accept, Authorization\r\n",
        "Cache-Control: max-age=60\r\nAge: 60\r\n",
        "Cache-Control: max-age=60\r\nAge: 600\r\n",
    ];
    for headers in cases {
        let (url, seen) = server(move |_, _| (reply(headers, "x"), false));
        let mut c = Client::new();
        for _ in 0..3 {
            assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "x");
        }
        assert_eq!(hits(&seen), 3, "{headers}");
    }
}

#[test]
fn private_and_must_revalidate_follow_the_rules_of_a_private_cache() {
    // `private` may be stored by a private cache. `must-revalidate` only matters once the reply is stale.
    for (headers, expected) in [("Cache-Control: private, max-age=3600\r\n", 1), ("Cache-Control: max-age=3600, must-revalidate\r\n", 1), ("Cache-Control: max-age=0, must-revalidate\r\n", 3)] {
        let (url, seen) = server(move |_, _| (reply(headers, "x"), false));
        let mut c = Client::new();
        for _ in 0..3 {
            ask(&mut c, &url, &[], CacheMode::Default).unwrap();
        }
        assert_eq!(hits(&seen), expected, "{headers}");
    }
}

#[test]
fn no_store_mode_neither_reads_nor_writes() {
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    ask(&mut c, &url, &[], CacheMode::NoStore).unwrap();
    assert_eq!(hits(&seen), 2);
    // The stored copy is still there, and a no-store request that came before does not invalidate it.
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    assert_eq!(hits(&seen), 2);
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    ask(&mut c, &url, &[], CacheMode::NoStore).unwrap();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    assert_eq!(hits(&seen), 2);
}

#[test]
fn reload_goes_to_the_network_and_refreshes_the_stored_reply() {
    let (url, seen) = server(|_, n| (reply(FRESH, if n == 0 { "old" } else { "new" }), false));
    let mut c = Client::new();
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "old");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Reload)), "new");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "new");
    assert_eq!(hits(&seen), 2);
}

#[test]
fn no_cache_and_a_stale_reply_send_the_request_whole_and_the_new_reply_is_stored() {
    // The server answers a conditional request with 304 and any other with 200: the client never asks conditionally, so the page and the
    // records always show a 200 from the wire.
    let (url, seen) = server(|head, n| {
        if head.to_ascii_lowercase().contains("if-none-match") {
            (b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\n\r\n".to_vec(), false)
        } else {
            (reply("Cache-Control: max-age=3600\r\nETag: \"v1\"\r\n", &format!("body {n}")), false)
        }
    });
    let mut c = Client::new();
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "body 0");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::NoCache)), "body 1");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "body 1");
    assert_eq!(hits(&seen), 2);
    assert!(seen.lock().unwrap().iter().all(|h| !h.to_ascii_lowercase().contains("if-none-match")));
}

#[test]
fn a_stale_reply_with_a_validator_is_fetched_again_and_a_changed_one_replaces_it() {
    let (url, seen) = server(|_, n| (reply(if n < 2 { "Cache-Control: max-age=0\r\nETag: \"v1\"\r\n" } else { "Cache-Control: max-age=3600\r\nETag: \"v2\"\r\n" }, &format!("body {n}")), false));
    let mut c = Client::new();
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "body 0");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "body 1");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "body 2");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "body 2");
    assert_eq!(hits(&seen), 3);
}

#[test]
fn a_hit_is_a_completion_for_the_agent_as_a_reply_from_the_server_is() {
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    let feed = c.track_completions();
    for _ in 0..2 {
        let (r, _) = c.send_once_mode(&Request::get(&url), MAX, |_| false, CacheMode::Default).unwrap();
        assert_eq!(r.status, 200);
    }
    assert_eq!(hits(&seen), 1);
    let done: Vec<_> = feed.lock().unwrap().iter().map(|d| (d.method, d.url.clone(), d.status)).collect();
    assert_eq!(done.len(), 2, "{done:?}");
    assert!(done.iter().all(|(m, u, s)| *m == Method::Get && u == &url.to_string() && *s == 200));
}

#[test]
fn a_hit_keeps_its_body_for_the_capture_as_a_reply_from_the_server_does() {
    let capture = Arc::new(crate::capture::Capture::default());
    capture.arm(None, None, crate::trace::next_id());
    let (url, seen) = fixed(FRESH, "hello");
    let mut c = Client::new();
    c.use_capture(capture.clone());
    for _ in 0..2 {
        assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "hello");
    }
    assert_eq!(hits(&seen), 1);
    let held: Vec<_> = (1..4096).filter_map(|id| capture.get(id).ok()).collect();
    assert_eq!(held.len(), 2, "one entry for each request");
    for e in &held {
        let res = e.res.as_ref().unwrap();
        assert_eq!((e.method.as_str(), e.status, res.bytes.as_slice(), res.ended), ("GET", 200, &b"hello"[..], true));
    }
}

#[test]
fn force_cache_uses_a_fresh_reply_and_only_if_cached_never_calls_the_server() {
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    assert!(ask(&mut c, &url, &[], CacheMode::OnlyIfCached).is_err());
    assert_eq!(hits(&seen), 0);
    // A miss with `force-cache` goes to the network and stores.
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::ForceCache)), "x");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::ForceCache)), "x");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::OnlyIfCached)), "x");
    assert_eq!(hits(&seen), 1);
}

#[test]
fn requests_with_authorization_range_conditions_or_a_cache_header_go_to_the_network() {
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    let mut n = 1;
    for header in [("authorization", "t"), ("range", "bytes=0-1"), ("if-none-match", "\"a\""), ("if-modified-since", "x"), ("cache-control", "no-cache"), ("pragma", "no-cache")] {
        ask(&mut c, &url, &[header], CacheMode::Default).unwrap();
        n += 1;
        assert_eq!(hits(&seen), n, "{header:?}");
    }
    // None of them replaced the stored copy.
    ask(&mut c, &url, &[("accept", "application/json")], CacheMode::Default).unwrap();
    assert_eq!(hits(&seen), n);
}

#[test]
fn a_request_without_credentials_or_with_a_rule_goes_to_the_network() {
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    let req = Request { method: Method::Get, url: &url, headers: &[], body: b"", cookies: Cookies { on: false, ctx: Ctx::Embedded } };
    c.send_once_mode(&req, MAX, |_| false, CacheMode::Default).unwrap();
    assert_eq!(hits(&seen), 2);
    let routes = Arc::new(routes::Routes::default());
    routes.add(routes::Spec { url: "**/data".into(), method: None, action: routes::Action::Fulfill { status: 200, headers: vec![], body: routes::Body::Text(b"mock".to_vec()) }, times: None }).unwrap();
    c.use_routes(routes);
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "mock");
    assert_eq!(hits(&seen), 2);
}

#[test]
fn an_unsafe_method_removes_the_stored_reply() {
    let (url, seen) = fixed(FRESH, "x");
    let mut c = Client::new();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    c.send_once(&Request { method: Method::Post, url: &url, headers: &[], body: b"1", cookies: Cookies::default() }, MAX).unwrap();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    assert_eq!(hits(&seen), 3);
}

#[test]
fn a_reply_that_scripts_stored_answers_and_the_other_way_round() {
    let (url, seen) = fixed(FRESH, "shared");
    let mut c = Client::new();
    let req = Request::get(&url);
    let mut s = c.send_stream_cached(&req).unwrap();
    let mut body = Vec::new();
    s.body.read_to_end(&mut body).unwrap();
    c.keep(&s, &body);
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "shared");
    assert_eq!(hits(&seen), 1);
    let (url, seen) = fixed(FRESH, "shared");
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    let s = c.send_stream_cached(&Request::get(&url)).unwrap();
    assert_eq!((s.response.body.as_slice(), hits(&seen)), (&b"shared"[..], 1));
}

#[test]
fn sessions_with_other_cookies_never_see_each_others_reply() {
    // The reply depends on the cookie. It says `max-age` but not `public`, so it belongs to the jar that stored it.
    let who = |head: &str, _| {
        let name = head.to_ascii_lowercase().split("cookie: sid=").nth(1).and_then(|r| r.split("\r\n").next()).unwrap_or("nobody").to_string();
        (reply("Cache-Control: max-age=3600\r\n", &format!("hello {name}")), false)
    };
    let (url, seen) = server(who);
    let (mut a, mut b) = (Client::new(), Client::new());
    b.cache = a.cache.clone();
    for (client, name) in [(&mut a, "a"), (&mut b, "b")] {
        let jar = Arc::new(Mutex::new(Jar::default()));
        {
            let mut jar = jar.lock().unwrap();
            let now = jar.now();
            jar.set(&cookie::At::of(&url), &format!("sid={name}"), cookie::Via::Script, now);
        }
        client.use_jar(jar);
    }
    assert_eq!(text(ask(&mut a, &url, &[], CacheMode::Default)), "hello a");
    assert_eq!(text(ask(&mut a, &url, &[], CacheMode::Default)), "hello a");
    assert_eq!(hits(&seen), 1);
    assert_eq!(text(ask(&mut b, &url, &[], CacheMode::Default)), "hello b");
    assert_eq!(hits(&seen), 2);
    // Jar A asks again: its own reply was replaced by B's, so it sees A's data again and never B's.
    assert_eq!(text(ask(&mut a, &url, &[], CacheMode::Default)), "hello a");
}

#[test]
fn a_connection_dropped_in_the_body_stores_nothing() {
    let (url, seen) = server(|_, n| {
        if n == 0 {
            (format!("HTTP/1.1 200 OK\r\nCache-Control: max-age=3600\r\nContent-Length: 100\r\n\r\n{}", "x".repeat(10)).into_bytes(), true)
        } else {
            (reply("Cache-Control: max-age=3600\r\n", "whole"), false)
        }
    });
    let mut c = Client::new();
    assert!(ask(&mut c, &url, &[], CacheMode::Default).is_err());
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "whole");
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "whole");
    assert_eq!(hits(&seen), 2);
}

#[test]
fn a_body_over_the_limit_fails_and_is_not_stored() {
    let (url, seen) = fixed(FRESH, "0123456789");
    let mut c = Client::new();
    let req = Request::get(&url);
    assert!(c.send_once_mode(&req, 5, |_| false, CacheMode::Default).is_err());
    assert_eq!(text(ask(&mut c, &url, &[], CacheMode::Default)), "0123456789");
    // A stored reply over the limit of this request is not given out either.
    assert!(c.send_once_mode(&req, 5, |_| false, CacheMode::Default).is_err());
    assert_eq!(hits(&seen), 3);
}

#[test]
fn a_slow_server_is_asked_once() {
    let (url, seen) = server(|_, _| {
        std::thread::sleep(Duration::from_millis(250));
        (reply(FRESH, "slow"), false)
    });
    let mut c = Client::new();
    ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    let t = Instant::now();
    for _ in 0..20 {
        ask(&mut c, &url, &[], CacheMode::Default).unwrap();
    }
    assert!(t.elapsed() < Duration::from_millis(100), "{:?}", t.elapsed());
    assert_eq!(hits(&seen), 1);
}

#[test]
fn a_stream_reply_is_not_stored_and_a_redirect_is_not_followed_or_stored() {
    let (url, seen) = server(|_, _| (b"HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nCache-Control: max-age=3600\r\nContent-Length: 0\r\n\r\n".to_vec(), false));
    let mut c = Client::new();
    for _ in 0..2 {
        assert_eq!(ask(&mut c, &url, &[], CacheMode::Default).unwrap().status, 302);
    }
    assert_eq!(hits(&seen), 2);
    let (url, seen) = fixed("Cache-Control: max-age=3600\r\nContent-Type: text/event-stream\r\n", "data: 1\n\n");
    for _ in 0..2 {
        let (r, live) = c.send_once_mode(&Request::get(&url), MAX, |r| r.header("content-type") == Some("text/event-stream"), CacheMode::Default).unwrap();
        assert!(live.is_some() && r.body.is_empty());
    }
    assert_eq!(hits(&seen), 2);
}
