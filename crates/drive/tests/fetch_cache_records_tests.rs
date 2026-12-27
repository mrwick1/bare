//! A `fetch` that the HTTP cache answers is still a request for the agent: `expect request`, the `network` list and the body capture
//! see it as they see a reply from the server. A loopback server counts what reaches it.

use bare_drive::run::{Options, Redactor};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

const INDEX: &str = r#"<!doctype html><title>t</title><button id=a onclick="go('/api')">api</button><button id=e onclick="go('/etag')">etag</button><button id=x onclick="var q=new XMLHttpRequest();q.open('GET','/api');q.onload=function(){window.done=(window.done||0)+1};q.send()">xhr</button>
<script>window.done = 0; function go(u) { fetch(u).then(function (r) { return r.text() }).then(function () { window.done++ }) }</script>"#;

#[derive(Default)]
struct Hits {
    api: AtomicUsize,
    etag: AtomicUsize,
}

fn serve(hits: Arc<Hits>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let hits = hits.clone();
            std::thread::spawn(move || connection(s, &hits));
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn connection(mut s: TcpStream, hits: &Hits) {
    let (mut seen, mut piece) = (Vec::new(), [0u8; 4096]);
    loop {
        let end = loop {
            if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            match s.read(&mut piece) {
                Ok(0) | Err(_) => return,
                Ok(n) => seen.extend_from_slice(&piece[..n]),
            }
        };
        let head = String::from_utf8_lossy(&seen[..end]).to_ascii_lowercase();
        seen.drain(..end);
        let r = if head.starts_with("get /api ") {
            hits.api.fetch_add(1, SeqCst);
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: max-age=3600\r\nContent-Length: 11\r\n\r\n{\"n\":\"cfg\"}".to_string()
        } else if head.starts_with("get /etag ") && head.contains("if-none-match: \"v1\"\r\n") {
            hits.etag.fetch_add(1, SeqCst);
            "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nCache-Control: max-age=0\r\n\r\n".to_string()
        } else if head.starts_with("get /etag ") {
            hits.etag.fetch_add(1, SeqCst);
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: max-age=0\r\nETag: \"v1\"\r\nContent-Length: 11\r\n\r\n{\"n\":\"cfg\"}".to_string()
        } else {
            format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nContent-Length: {}\r\n\r\n{INDEX}", INDEX.len())
        };
        if s.write_all(r.as_bytes()).is_err() {
            return;
        }
    }
}

fn journey(origin: String, steps: &str) -> bare_drive::run::Report {
    let src = format!("open ${{ORIGIN}}/\n{steps}");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let list = parse(&src, &HashMap::from([("ORIGIN".to_string(), origin)])).unwrap();
            let mut session = bare_drive::run::Session::new(&Options { size: (800, 600), timeout: Duration::from_secs(3), out: None, window: false, progress: false });
            session.track_step_events(&list, &Options { size: (800, 600), timeout: Duration::from_secs(3), out: None, window: false, progress: false });
            let opt = Options { size: (800, 600), timeout: Duration::from_secs(3), out: None, window: false, progress: false };
            let mut red = Redactor::default();
            for step in &list {
                if !session.step(step, &opt, &mut red) {
                    break;
                }
            }
            session.finish()
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_second_fetch_that_the_cache_answers_is_still_a_request_for_expect_and_the_network_list() {
    let hits = Arc::new(Hits::default());
    let steps = "click css=#a\nexpect js \"window.done === 1\"\nclick css=#a\nexpect request url~/api method=GET status=200\nexpect js \"window.done === 2\"";
    let rep = journey(serve(hits.clone()), steps);
    assert!(rep.ok, "{:?}", rep.failure.as_ref().map(|f| &f.1.message));
    let api: Vec<_> = rep.net.iter().filter(|(_, r)| r.url.ends_with("/api")).map(|(_, r)| r).collect();
    assert_eq!(api.len(), 2, "one record for each fetch: {api:?}");
    assert!(api.iter().all(|r| r.status == 200 && r.error.is_none()), "{api:?}");
    assert_eq!(api[1].bytes, 11);
}


#[test]
fn a_hit_is_marked_cached_and_a_stale_reply_shows_what_the_server_sent() {
    let hits = Arc::new(Hits::default());
    let steps = "click css=#e\nexpect js \"window.done === 1\"\nclick css=#e\nexpect request url~/etag method=GET status=200\nexpect js \"window.done === 2\"\nclick css=#a\nexpect js \"window.done === 3\"\nclick css=#x\nexpect request url~/api method=GET status=200\nexpect js \"window.done === 4\"";
    let rep = journey(serve(hits.clone()), steps);
    assert!(rep.ok, "{:?}", rep.failure.as_ref().map(|f| &f.1.message));
    assert_eq!((hits.etag.load(SeqCst), hits.api.load(SeqCst)), (2, 1), "the stale reply goes to the server, the fresh one does not");
    let seen = |end: &str| rep.net.iter().filter(|(_, r)| r.url.ends_with(end)).map(|(_, r)| (r.status, r.cached)).collect::<Vec<_>>();
    assert_eq!(seen("/etag"), [(200, false), (200, false)]);
    assert_eq!(seen("/api"), [(200, false), (200, true)], "the XHR hit has a record too");
}
