use crate::cause;
use crate::http::{Client, Method, Request};
use crate::routes::{Action, Asked, Body, Fail, Routes, Spec};
use bare_url::Url;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn spec(url: &str, method: Option<&str>, action: Action) -> Spec {
    Spec { url: url.into(), method: method.map(Into::into), action, times: None }
}

fn fulfill(status: u16, body: &str) -> Action {
    Action::Fulfill { status, headers: vec![], body: Body::Text(body.into()) }
}

/// A server that answers `n` requests with `reply` and `headers`. Gives its URL and how many requests came.
fn server(n: usize, headers: &'static str, reply: &'static str) -> (Url, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/api/items", listener.local_addr().unwrap())).unwrap();
    let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        for _ in 0..n {
            let Ok((mut socket, _)) = listener.accept() else { return };
            let mut input = BufReader::new(socket.try_clone().unwrap());
            loop {
                let mut line = String::new();
                input.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{reply}", reply.len());
            socket.write_all(head.as_bytes()).unwrap();
        }
    });
    (url, seen)
}

fn client(routes: &Arc<Routes>) -> Client {
    let mut c = Client::new();
    c.use_routes(routes.clone());
    c
}

fn get(c: &mut Client, url: &Url) -> (u16, String) {
    let r = c.send(&Request::get(url)).unwrap();
    (r.status, String::from_utf8_lossy(&r.body).into_owned())
}

fn nowhere() -> Url {
    // Nothing listens here: a request that reaches the network fails.
    Url::parse("http://127.0.0.1:1/api/items").unwrap()
}

fn matches(pattern: &str, url: &str) -> bool {
    let routes = Routes::default();
    routes.add(spec(pattern, None, fulfill(200, ""))).unwrap();
    routes.matches("GET", &Url::parse(url).unwrap())
}

#[test]
fn a_mocked_500_reaches_the_caller_with_no_server() {
    let routes = Arc::new(Routes::default());
    let mut headers = Vec::new();
    headers.push(("X-Test".to_string(), "yes".to_string()));
    routes.add(spec("**/api/items", None, Action::Fulfill { status: 500, headers, body: Body::Text(b"boom".to_vec()) })).unwrap();
    let mut c = client(&routes);
    let r = c.send(&Request::get(&nowhere())).unwrap();
    assert_eq!((r.status, r.body.as_slice(), r.header("x-test"), r.header("content-length")), (500, &b"boom"[..], Some("yes"), Some("4")));
}

#[test]
fn abort_fails_with_the_kind_that_was_asked_for() {
    for (fail, kind) in [(Fail::Failed, "connect failed"), (Fail::Refused, "connect refused"), (Fail::Timeout, "connect timeout"), (Fail::Reset, "reset"), (Fail::Dns, "dns")] {
        let routes = Arc::new(Routes::default());
        routes.add(spec("**/api/*", None, Action::Abort(fail))).unwrap();
        let Err(e) = client(&routes).send(&Request::get(&nowhere())) else { panic!("{fail:?} did not fail") };
        assert!(cause::describe(&*e).starts_with(kind), "{fail:?}: {e}");
    }
}

#[test]
fn delay_waits_and_then_reaches_the_server() {
    let (url, seen) = server(1, "", "real");
    let routes = Arc::new(Routes::default());
    routes.add(spec("**/api/items", None, Action::Delay(150))).unwrap();
    let t = Instant::now();
    assert_eq!(get(&mut client(&routes), &url), (200, "real".into()));
    assert!(t.elapsed() >= Duration::from_millis(150));
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn times_one_answers_once_and_the_rule_goes() {
    let (url, _) = server(1, "", "real");
    let routes = Arc::new(Routes::default());
    routes.add(Spec { times: Some(1), ..spec("**/api/items", None, fulfill(503, "down")) }).unwrap();
    let mut c = client(&routes);
    assert_eq!(get(&mut c, &url), (503, "down".into()));
    assert!(!routes.any() && routes.list().is_empty());
    assert_eq!(get(&mut c, &url), (200, "real".into()));
}

#[test]
fn the_last_rule_that_matches_wins_and_the_method_must_fit() {
    let routes = Arc::new(Routes::default());
    routes.add(spec("**/api/*", None, fulfill(200, "general"))).unwrap();
    let specific = routes.add(spec("**/api/items", Some("GET"), fulfill(404, "specific"))).unwrap();
    routes.add(spec("**/api/items", Some("POST"), fulfill(201, "post"))).unwrap();
    let mut c = client(&routes);
    assert_eq!(get(&mut c, &nowhere()), (404, "specific".into()));
    assert!(routes.remove(specific));
    assert_eq!(get(&mut c, &nowhere()), (200, "general".into()));
    assert_eq!(routes.list().len(), 2);
    assert_eq!(routes.clear(), 2);
    assert!(!routes.any());
}

#[test]
fn the_glob_forms() {
    assert!(matches("https://x.test/api/*", "https://x.test/api/users"));
    assert!(!matches("https://x.test/api/*", "https://x.test/api/users/1"));
    assert!(matches("https://x.test/api/**", "https://x.test/api/users/1?a=b"));
    assert!(matches("/api/*", "https://x.test/api/users"));
    assert!(!matches("/api/*", "https://x.test/v2/api/users"));
    assert!(matches("api/users", "https://x.test/v2/api/users"));
    assert!(matches("**/*.json", "https://x.test/a/b.json"));
    assert!(matches("https://x.test/a?c", "https://x.test/abc"));
    assert!(!matches("https://x.test/a?c", "https://x.test/a/c"));
    assert!(!matches("https://x.test/API", "https://x.test/api"));
    assert!(!matches("https://y.test/**", "https://x.test/api"));
}

#[test]
fn a_cached_url_is_not_answered_from_the_cache_while_a_rule_matches_and_a_mock_is_not_stored() {
    let (url, seen) = server(1, "Cache-Control: public, max-age=600\r\n", "cached");
    let routes = Arc::new(Routes::default());
    let mut c = client(&routes);
    assert_eq!(get(&mut c, &url), (200, "cached".into()));
    assert_eq!(get(&mut c, &url), (200, "cached".into()), "the second one comes from the cache");
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
    let id = routes.add(spec("**/api/items", None, Action::Fulfill { status: 200, headers: vec![("Cache-Control".into(), "public, max-age=600".into())], body: Body::Text(b"mock".to_vec()) })).unwrap();
    assert_eq!(get(&mut c, &url), (200, "mock".into()));
    routes.remove(id);
    assert_eq!(get(&mut c, &url), (200, "cached".into()), "the mock did not replace the stored reply");
    assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_cross_origin_answer_gets_cors_headers_and_a_preflight_is_answered() {
    let routes = Arc::new(Routes::default());
    routes.add(spec("**/api/items", None, fulfill(200, "{}"))).unwrap();
    let mut c = client(&routes);
    let headers = [("Origin", "http://app.test")];
    let r = c.send_once(&Request { headers: &headers, ..Request::get(&nowhere()) }, 1000).unwrap();
    assert_eq!((r.header("access-control-allow-origin"), r.header("vary")), (Some("http://app.test"), Some("Origin")));
    let same = [("Origin", "http://127.0.0.1:1")];
    let r = c.send_once(&Request { headers: &same, ..Request::get(&nowhere()) }, 1000).unwrap();
    assert_eq!(r.header("access-control-allow-origin"), None);
    let pre = [("Origin", "http://app.test"), ("Access-Control-Request-Method", "POST"), ("Access-Control-Request-Headers", "content-type")];
    let r = c.send_once(&Request { method: Method::Options, headers: &pre, ..Request::get(&nowhere()) }, 1000).unwrap();
    assert_eq!(r.status, 204);
    assert_eq!((r.header("access-control-allow-origin"), r.header("access-control-allow-methods"), r.header("access-control-allow-headers")), (Some("http://app.test"), Some("POST"), Some("content-type")));
}

#[test]
fn a_preflight_is_not_a_hit_and_a_rule_for_options_wins() {
    let routes = Routes::default();
    routes.add(Spec { times: Some(1), ..spec("**/api/items", Some("POST"), fulfill(201, "")) }).unwrap();
    let url = nowhere();
    let asked = |method, preflight| Asked { method, url: &url, origin: Some("http://app.test"), credentials: false, preflight };
    assert!(routes.answer(&asked("OPTIONS", Some(("POST", None)))).is_some());
    assert_eq!(routes.list().len(), 1, "the preflight did not use the rule up");
    routes.add(spec("**/api/items", Some("OPTIONS"), fulfill(200, "mine"))).unwrap();
    match routes.answer(&asked("OPTIONS", Some(("POST", None)))) {
        Some(crate::routes::Answer::Fulfill { status, body, .. }) => assert_eq!((status, body.as_slice()), (200, &b"mine"[..])),
        _ => panic!("no answer"),
    }
}

#[test]
fn a_body_file_is_read_when_the_rule_answers_and_a_bad_file_is_refused_at_once() {
    let dir = std::env::temp_dir().join(format!("bare-routes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("items.json");
    std::fs::write(&file, "[1]").unwrap();
    let routes = Arc::new(Routes::default());
    routes.add(spec("**/api/items", None, Action::Fulfill { status: 200, headers: vec![], body: Body::File(file.clone()) })).unwrap();
    assert!(routes.add(spec("**/x", None, Action::Fulfill { status: 200, headers: vec![], body: Body::File(dir.clone()) })).is_err());
    std::fs::write(&file, "[1,2]").unwrap();
    assert_eq!(get(&mut client(&routes), &nowhere()), (200, "[1,2]".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_client_with_no_rule_works_as_before() {
    let (url, _) = server(1, "", "plain");
    assert_eq!(get(&mut client(&Arc::new(Routes::default())), &url), (200, "plain".into()));
}

#[test]
fn forks_keep_the_rules_also_a_download_fork_with_connections_of_its_own() {
    let routes = Arc::new(Routes::default());
    routes.add(spec("**/api/items", None, fulfill(418, "tea"))).unwrap();
    let c = client(&routes);
    for mut fork in [c.fork(), c.fork_alone()] {
        assert_eq!(get(&mut fork, &nowhere()), (418, "tea".into()));
    }
}
