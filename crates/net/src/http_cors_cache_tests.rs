//! The reply to a CORS request (a font or a `fetch` of another site) is stored. Each origin has its own copy, with and without cookies,
//! and a request without CORS has another one. A loopback server counts the requests that reach it.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A server that answers each request with `headers` and its number as the body.
fn serve(headers: &'static str) -> Url {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/a.woff2", listener.local_addr().unwrap())).unwrap();
    let count = AtomicUsize::new(0);
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let _ = s.read(&mut [0u8; 4096]);
            let body = count.fetch_add(1, Ordering::SeqCst).to_string();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len());
        }
    });
    url
}

const ON: Cookies = Cookies { on: true, ctx: Ctx::Embedded };
const OFF: Cookies = Cookies { on: false, ctx: Ctx::Embedded };
const A: &[(&str, &str)] = &[("origin", "https://a.example")];
const B: &[(&str, &str)] = &[("origin", "https://b.example")];

/// As the page loads a font: the body streams, and the caller gives it back with `keep`.
fn load(c: &mut Client, url: &Url, headers: &[(&str, &str)], cookies: Cookies) -> String {
    let mut s = c.send_stream_cached(&Request { headers, cookies, ..Request::get(url) }).unwrap();
    let mut body = Vec::new();
    s.body.read_to_end(&mut body).unwrap();
    c.keep(&s, &body);
    String::from_utf8(body).unwrap()
}

fn fetch(c: &mut Client, url: &Url, headers: &[(&str, &str)], cookies: Cookies) -> String {
    let req = Request { headers, cookies, ..Request::get(url) };
    String::from_utf8(c.send_once_mode(&req, 1 << 20, |_| false, CacheMode::Default).unwrap().0.body.clone()).unwrap()
}

#[test]
fn each_origin_has_its_own_copy_and_a_plain_request_another() {
    for get in [load, fetch] {
        let url = serve("Cache-Control: public, max-age=60\r\nAccess-Control-Allow-Origin: https://a.example\r\n");
        let mut c = Client::new();
        for _ in 0..2 {
            assert_eq!(get(&mut c, &url, A, ON), "0");
            assert_eq!(get(&mut c, &url, B, ON), "1");
            assert_eq!(get(&mut c, &url, A, OFF), "2");
            assert_eq!(get(&mut c, &url, &[], ON), "3");
        }
    }
}

#[test]
fn a_font_and_a_fetch_of_one_origin_share_a_copy() {
    let url = serve("Cache-Control: public, max-age=60\r\nVary: Origin\r\n");
    let mut c = Client::new();
    assert_eq!(load(&mut c, &url, A, ON), "0");
    assert_eq!(fetch(&mut c, &url, A, ON), "0");
}

#[test]
fn a_private_reply_stays_with_its_profile() {
    let url = serve("Cache-Control: max-age=60\r\n");
    let mut c = Client::new();
    assert_eq!(fetch(&mut c, &url, A, ON), "0");
    let mut other = c.fork();
    other.use_jar(Arc::new(Mutex::new(Jar::default())));
    assert_eq!(fetch(&mut other, &url, A, ON), "1");
}

#[test]
fn a_post_makes_the_copies_old() {
    let url = serve("Cache-Control: public, max-age=60\r\n");
    let mut c = Client::new();
    assert_eq!(fetch(&mut c, &url, A, ON), "0");
    assert_eq!(fetch(&mut c, &url, A, OFF), "1");
    assert_eq!(fetch(&mut c, &url, &[], ON), "2");
    c.send_once(&Request { headers: A, method: Method::Post, body: b"x", ..Request::get(&url) }, 1 << 20).unwrap();
    assert_eq!(fetch(&mut c, &url, A, ON), "4");
    assert_eq!(fetch(&mut c, &url, A, OFF), "5");
    assert_eq!(fetch(&mut c, &url, &[], ON), "6");
}

#[test]
fn a_reply_with_no_life_or_with_credentials_is_asked_again() {
    for (cache, extra) in [("Cache-Control: no-store\r\n", ("accept", "*/*")), ("Cache-Control: public, max-age=60\r\n", ("authorization", "x"))] {
        let url = serve(cache);
        let mut c = Client::new();
        for get in [load, fetch] {
            let first = get(&mut c, &url, &[A[0], extra], ON);
            assert_ne!(get(&mut c, &url, &[A[0], extra], ON), first);
        }
    }
}
