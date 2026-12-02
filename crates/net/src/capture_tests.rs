use crate::capture::{Capture, Part, RING, Side};
use crate::http::{Client, Request};
use bare_url::Url;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

/// Answers `n` requests with `reply`, reading each request body by its `Content-Length`.
fn server(n: usize, content_type: &'static str, reply: Vec<u8>) -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/api", listener.local_addr().unwrap())).unwrap();
    thread::spawn(move || {
        for _ in 0..n {
            let (mut socket, _) = listener.accept().unwrap();
            let mut input = BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                input.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
            }
            input.read_exact(&mut vec![0; length]).unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n", reply.len());
            socket.write_all(head.as_bytes()).unwrap();
            socket.write_all(&reply).unwrap();
        }
    });
    url
}

fn client(capture: &Arc<Capture>) -> Client {
    let mut c = Client::new();
    c.use_capture(capture.clone());
    c
}

fn fetch(client: &mut Client, url: &Url, body: &[u8]) -> Vec<u8> {
    let headers = [("Content-Type", "application/json")];
    let request = if body.is_empty() { Request::get(url) } else { Request::post(url, &headers, body) };
    let mut streamed = client.send_stream_once(&request).unwrap();
    let mut out = Vec::new();
    streamed.body.read_to_end(&mut out).unwrap();
    out
}

/// The numbers that the ring holds, newest last.
fn ids(capture: &Capture) -> Vec<u64> {
    (1..4096).filter(|id| capture.get(*id).is_ok()).collect()
}

#[test]
fn a_reply_body_and_a_request_body_are_read_back_by_number() {
    let capture = Arc::new(Capture::default());
    capture.arm(None, None, crate::trace::next_id());
    let url = server(1, "application/json", br#"{"ok":true}"#.to_vec());
    let got = fetch(&mut client(&capture), &url, br#"{"q":1}"#);
    assert_eq!(got, br#"{"ok":true}"#);
    let id = ids(&capture)[0];
    let e = capture.get(id).unwrap();
    assert_eq!((e.method.as_str(), e.status), ("POST", 200));
    let (req, res) = (e.req.unwrap(), e.res.unwrap());
    assert_eq!((req.bytes.as_slice(), req.content_type.as_str()), (&br#"{"q":1}"#[..], "application/json"));
    assert_eq!((res.bytes.as_slice(), res.content_type.as_str(), res.ended, res.truncated()), (&br#"{"ok":true}"#[..], "application/json", true, false));
}

#[test]
fn a_body_over_max_bytes_is_cut_and_says_so() {
    let capture = Arc::new(Capture::default());
    capture.arm(Some(10), None, crate::trace::next_id());
    let url = server(1, "text/plain", vec![b'a'; 100]);
    assert_eq!(fetch(&mut client(&capture), &url, b"").len(), 100);
    let res = capture.get(ids(&capture)[0]).unwrap().res.unwrap();
    assert_eq!((res.bytes.len(), res.total, res.truncated(), res.ended), (10, 100, true, true));
}

#[test]
fn a_body_that_the_page_drops_early_is_kept_as_not_ended() {
    let capture = Arc::new(Capture::default());
    capture.arm(None, None, crate::trace::next_id());
    let url = server(1, "text/plain", vec![b'a'; 100]);
    let mut c = client(&capture);
    let mut streamed = c.send_stream_once(&Request::get(&url)).unwrap();
    streamed.body.read_exact(&mut [0; 40]).unwrap();
    drop(streamed);
    let res = capture.get(ids(&capture)[0]).unwrap().res.unwrap();
    assert_eq!((res.bytes.len(), res.ended), (40, false));
}

#[test]
fn capture_off_holds_nothing_and_a_url_filter_skips_other_urls() {
    let capture = Arc::new(Capture::default());
    let url = server(2, "text/plain", b"hello".to_vec());
    fetch(&mut client(&capture), &url, b"");
    assert_eq!((capture.held(), capture.on()), (0, false));
    capture.arm(None, Some("/nothing".into()), crate::trace::next_id());
    fetch(&mut client(&capture), &url, b"");
    assert_eq!(capture.held(), 0);
    let off = capture.get(0).unwrap_err();
    assert!(off.contains("capture was off"), "{off}");
    assert_eq!(capture.disarm(), 0);
}

#[test]
fn the_ring_drops_the_oldest_body_at_8_mib_and_names_the_cause() {
    let capture = Capture::default();
    capture.arm(None, None, 1);
    let part = |n: usize| Part { bytes: vec![0; n], total: n as u64, ended: true, ..Part::default() };
    for id in 1..=3 {
        capture.put(id, "GET", 200, Side::Response, part(3 << 20));
    }
    assert!(capture.held() <= RING);
    assert!(capture.get(1).unwrap_err().contains("the ring dropped it"));
    assert!(capture.get(2).is_ok() && capture.get(3).is_ok());
    assert!(capture.get(99).unwrap_err().contains("did not match"));
    assert!(capture.disarm() > 0);
    assert_eq!(capture.held(), 0);
}

#[test]
fn a_client_with_no_capture_works_as_before() {
    let url = server(1, "text/plain", b"plain".to_vec());
    assert_eq!(fetch(&mut Client::new(), &url, b""), b"plain");
}
