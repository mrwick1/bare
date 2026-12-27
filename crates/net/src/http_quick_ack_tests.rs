//! A server that writes the head and the body of a reply apart, with Nagle on, does not cost 40 ms for each reply.
use crate::http::Client;
use bare_url::Url;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

/// One connection. Each reply is a head, then a body of `size` bytes in a second write. The socket keeps Nagle on, as Python does.
fn serve(size: usize) -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let (head, body) = (format!("HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Length: {size}\r\n\r\n"), vec![b'x'; size]);
        let mut request = [0u8; 4096];
        while socket.read(&mut request).is_ok_and(|n| n > 0) {
            let sent = socket.write_all(head.as_bytes()).and_then(|()| socket.write_all(&body));
            if sent.is_err() {
                break;
            }
        }
    });
    url
}

#[test]
fn a_reply_in_two_writes_does_not_wait_for_a_late_acknowledgement() {
    for size in [100, 20_000] {
        let url = serve(size);
        let mut client = Client::new();
        let start = Instant::now();
        for _ in 0..25 {
            assert_eq!(client.get(&url).unwrap().body.len(), size);
        }
        // A late acknowledgement costs 40 ms for each reply after the first: 1 s in all.
        assert!(start.elapsed() < Duration::from_millis(400), "{size} bytes: 25 replies took {:?}", start.elapsed());
    }
}
