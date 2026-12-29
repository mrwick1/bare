//! A reply with a `Vary` answers a request with the same values of the headers that it names, from memory and from the disk. A loopback
//! server counts the requests that reach it.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A server that answers each request with `headers` and its number as the body, and a request with `If-None-Match` with a 304.
fn serve(headers: &'static str) -> (Url, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/a.png", listener.local_addr().unwrap())).unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let count = hits.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut seen = [0u8; 4096];
            let n = s.read(&mut seen).unwrap_or(0);
            let body = count.fetch_add(1, Ordering::SeqCst).to_string();
            let _ = if seen[..n].windows(13).any(|w| w == b"If-None-Match") {
                write!(s, "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n{headers}\r\n")
            } else {
                write!(s, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len())
            };
        }
    });
    (url, hits)
}

/// As the page loads a picture or a script: the body streams, and the caller gives it back with `keep`.
fn load(c: &mut Client, url: &Url, headers: &[(&str, &str)]) -> String {
    let mut s = c.send_stream_cached(&Request { headers, ..Request::get(url) }).unwrap();
    let mut body = Vec::new();
    s.body.read_to_end(&mut body).unwrap();
    c.keep(&s, &body);
    String::from_utf8(body).unwrap()
}

fn fetch(c: &mut Client, url: &Url, headers: &[(&str, &str)]) -> String {
    let req = Request { headers, ..Request::get(url) };
    String::from_utf8(c.send_once_mode(&req, 1 << 20, |_| false, CacheMode::Default).unwrap().0.body.clone()).unwrap()
}

const WEBP: &[(&str, &str)] = &[("accept", "image/webp,*/*")];
const ANY: &[(&str, &str)] = &[("accept", "*/*")];

#[test]
fn the_same_headers_get_the_stored_reply_and_others_do_not() {
    for get in [load, fetch] {
        let (url, _) = serve("Cache-Control: public, max-age=60\r\nVary: Accept-Encoding, accept\r\nVary: Origin, X-None\r\n");
        let mut c = Client::new();
        assert_eq!(get(&mut c, &url, WEBP), "0");
        assert_eq!(get(&mut c, &url, WEBP), "0");
        assert_eq!(get(&mut c, &url, ANY), "1");
        // One slot for each URL, as in Chrome: the newest reply is the stored one.
        assert_eq!(get(&mut c, &url, ANY), "1");
        assert_eq!(get(&mut c, &url, WEBP), "2");
        assert_eq!(get(&mut c, &url, &[]), "3");
    }
}

#[test]
fn a_header_that_the_client_adds_counts_too() {
    for (header, other) in [
        ("Cache-Control: public, max-age=60\r\nVary: User-Agent\r\n", Identity { user_agent: "phone".into(), hints: vec![], accept_language: None }),
        ("Cache-Control: public, max-age=60\r\nVary: Accept-Language\r\n", Identity { user_agent: DEFAULT_USER_AGENT.into(), hints: vec![], accept_language: Some("ml".into()) }),
    ] {
        let (url, _) = serve(header);
        let mut a = Client::new();
        let mut b = a.fork();
        b.set_identity(other);
        assert_eq!(load(&mut a, &url, &[]), "0");
        assert_eq!(load(&mut b, &url, &[]), "1", "{header}");
        assert_eq!(load(&mut b, &url, &[]), "1", "{header}");
    }
}

#[test]
fn a_reply_that_depends_on_who_asks_is_never_stored() {
    for header in ["*", "Cookie", "Accept, cookie", "Authorization", "Origin, *"] {
        let line: &'static str = format!("Cache-Control: public, max-age=60\r\nVary: {header}\r\n").leak();
        for get in [load, fetch] {
            let (url, _) = serve(line);
            let mut c = Client::new();
            assert_eq!((get(&mut c, &url, WEBP), get(&mut c, &url, WEBP)), ("0".into(), "1".into()), "{header}");
        }
    }
}

#[test]
fn a_304_answers_with_the_stored_body_for_the_same_headers_only() {
    let (url, hits) = serve("Cache-Control: max-age=0\r\nETag: \"a\"\r\nVary: Accept\r\n");
    let mut c = Client::new();
    assert_eq!(load(&mut c, &url, WEBP), "0");
    assert_eq!(load(&mut c, &url, WEBP), "0", "a 304");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(load(&mut c, &url, ANY), "2", "asked without a validator");
}

#[test]
fn the_disk_keeps_the_headers_of_the_request() {
    let (url, hits) = serve("Cache-Control: public, max-age=60\r\nVary: Accept\r\n");
    let mut suffix = [0; 16];
    bare_os::random::fill(&mut suffix).unwrap();
    let dir = std::env::temp_dir().join(format!("bare-http-vary-{:032x}", u128::from_ne_bytes(suffix)));
    let new = || Client::new().with_disk_cache(Some(dir.clone()));
    assert_eq!(load(&mut new(), &url, WEBP), "0");
    assert_eq!(load(&mut new(), &url, WEBP), "0");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(load(&mut new(), &url, ANY), "1");
    std::fs::remove_dir_all(&dir).unwrap();
}
