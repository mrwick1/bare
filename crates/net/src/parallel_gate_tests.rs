//! The connect gate counts for each server. Servers that take a connection and never answer TLS stand in for dead hosts.

use crate::http::Client;
use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

/// A server that takes TCP and never answers the TLS hello. It closes each socket after `hold`. It sends on `accepted` for each
/// connection, and counts the sockets that are open at once.
struct Silent {
    port: u16,
    accepted: mpsc::Receiver<()>,
    most: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
}

fn silent(hold: Duration) -> Silent {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, accepted) = mpsc::channel();
    let (now, most, total) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (m, t) = (most.clone(), total.clone());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (tx, now, m, t) = (tx.clone(), now.clone(), m.clone(), t.clone());
            std::thread::spawn(move || {
                m.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                t.fetch_add(1, Ordering::SeqCst);
                tx.send(()).ok();
                // Read the hello, and keep the socket open for `hold`.
                stream.set_read_timeout(Some(hold)).unwrap();
                while stream.read(&mut [0u8; 1024]).is_ok_and(|n| n > 0) {}
                std::thread::sleep(hold);
                now.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Silent { port, accepted, most, total }
}

fn https(port: u16) -> bare_url::Url {
    bare_url::Url::parse(&format!("https://localhost:{port}/")).unwrap()
}

/// A plain server that answers each request with `ok` and closes.
fn quick() -> u16 {
    serve(TcpListener::bind("127.0.0.1:0").unwrap())
}

fn serve(listener: TcpListener) -> u16 {
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut seen = Vec::new();
                while !seen.ends_with(b"\r\n\r\n") {
                    let mut b = [0];
                    if s.read_exact(&mut b).is_err() {
                        return;
                    }
                    seen.push(b[0]);
                }
                std::io::Write::write_all(&mut s, b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").ok();
            });
        }
    });
    port
}

const LONG: Duration = Duration::from_secs(60);
const LIMIT: Duration = Duration::from_secs(10);

#[test]
fn dead_servers_do_not_stop_a_request_to_a_third_server() {
    let (a, b) = (silent(LONG), silent(LONG));
    let client = Client::new();
    // Two requests for each dead server fill the slots of both. They never end: the servers never answer.
    let _stuck: Vec<_> = [a.port, b.port, a.port, b.port].into_iter().map(|p| client.spawn(move |c| c.get(&https(p)).is_ok())).collect();
    a.accepted.recv_timeout(LIMIT).expect("a dead server got no connection");
    b.accepted.recv_timeout(LIMIT).expect("a dead server got no connection");
    let third = quick();
    let (tx, rx) = mpsc::channel();
    client.spawn(move |c| tx.send(c.get(&bare_url::Url::parse(&format!("http://127.0.0.1:{third}/")).unwrap()).map(|r| r.body.clone()).ok()).unwrap());
    assert_eq!(rx.recv_timeout(LIMIT).expect("the request to a third server waited for the dead ones"), Some(b"ok".to_vec()));
}

#[test]
fn at_most_two_connections_are_set_up_at_once_to_one_server() {
    let s = silent(Duration::from_millis(60));
    let client = Client::new();
    let port = s.port;
    let tasks: Vec<_> = (0..8).map(|_| client.spawn(move |c| c.get(&https(port)).err().map(|e| e.to_string()))).collect();
    // Each set-up ends with an error when the server closes: the slot must come back for the next request.
    let errors: Vec<_> = tasks.into_iter().map(|t| t.wait().unwrap()).collect();
    assert!(errors.iter().all(Option::is_some), "{errors:?}");
    assert_eq!(errors.len(), 8, "{errors:?}");
    assert_eq!(s.most.load(Ordering::SeqCst), 2, "{errors:?}");
    assert_eq!(s.total.load(Ordering::SeqCst), 8);
}

#[test]
fn slots_come_back_after_a_refused_connect() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let client = Client::new();
    let tasks: Vec<_> = (0..6).map(|_| client.spawn(move |c| c.get(&https(port)).is_err())).collect();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tasks.into_iter().for_each(|t| tx.send(t.wait()).unwrap()));
    for _ in 0..6 {
        assert_eq!(rx.recv_timeout(LIMIT).expect("a request waited for a slot that was never given back"), Some(true));
    }
}

#[test]
fn an_ipv6_host_goes_through_the_gate() {
    let Ok(listener) = TcpListener::bind("[::1]:0") else {
        eprintln!("skipped: no IPv6 loopback");
        return;
    };
    let port = serve(listener);
    let client = Client::new();
    // The key of the gate holds the host as the parser gives it ("::1"), and `localhost` resolves to ::1 first.
    let tasks: Vec<_> = ["[::1]", "localhost", "[::1]", "localhost"]
        .into_iter()
        .map(|host| {
            let u = bare_url::Url::parse(&format!("http://{host}:{port}/")).unwrap();
            client.spawn(move |c| c.get(&u).map(|r| r.body.clone()).map_err(|e| e.to_string()))
        })
        .collect();
    for t in tasks {
        assert_eq!(t.wait().unwrap(), Ok(b"ok".to_vec()));
    }
}

#[test]
fn while_the_first_set_up_to_a_new_server_hangs_the_others_wait_and_then_two_run_together() {
    let s = silent(Duration::from_millis(400));
    let client = Client::new();
    let port = s.port;
    let tasks: Vec<_> = (0..8).map(|_| client.spawn(move |c| c.get(&https(port)).is_err())).collect();
    s.accepted.recv_timeout(LIMIT).expect("the first set-up did not start");
    // The first set-up holds its socket for about 800 ms. No other set-up starts meanwhile.
    assert!(s.accepted.recv_timeout(Duration::from_millis(150)).is_err(), "a second set-up started beside a first one that hangs");
    tasks.into_iter().for_each(|t| assert_eq!(t.wait(), Some(true)));
    assert_eq!(s.total.load(Ordering::SeqCst), 8);
    assert_eq!(s.most.load(Ordering::SeqCst), 2);
}
