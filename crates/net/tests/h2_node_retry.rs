//! A request that the server did not start runs again, but not without a limit: a server that refuses everything costs two tries for
//! each request, and a server that closes its session in the middle of a load costs no more than one new connection. The server is
//! `tools/net/h2_node_edge.mjs` with the options `refuse` and `log`: it prints a line for each session and for each handled stream, so the
//! test counts what the client did even when every request fails. These tests skip (and say so) when `node` or `openssl` is missing.
#![cfg(target_os = "linux")]

#[path = "../../../tools/crypto/openssl_harness.rs"]
mod harness;

use bare_net::http::Client;
use bare_tls::trust_store;
use bare_url::Url;
use harness::{Pki, openssl_available};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct Node {
    child: Child,
    port: u16,
    lines: mpsc::Receiver<String>,
    _pki: Pki,
}

impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Node {
    /// The sessions and the handled streams ("METHOD PATH") that the server printed. It waits until the server is quiet for 300 ms.
    fn log(&self) -> (usize, Vec<String>) {
        let (mut conns, mut handled) = (0, Vec::new());
        while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(300)) {
            match line.strip_prefix("handled ") {
                Some(what) => handled.push(what.to_string()),
                None => conns += 1,
            }
        }
        (conns, handled)
    }
}

fn start(options: &str) -> Option<(Node, Client)> {
    if !openssl_available() || Command::new("node").arg("--version").stdout(Stdio::null()).status().is_err() {
        eprintln!("skipped: node or openssl is not installed");
        return None;
    }
    let pki = Pki::new();
    pki.leaf("good", "localhost", None);
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/net/h2_node_edge.mjs");
    let mut child = Command::new("node")
        .args([script, &port.to_string(), pki.dir.join("good.pem").to_str().unwrap(), pki.dir.join("good.key").to_str().unwrap(), options])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "listening");
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || reader.lines().map_while(Result::ok).for_each(|l| drop(tx.send(l))));
    let client = Client::with_roots(trust_store::decode_pem(&pki.root_pem()).unwrap());
    Some((Node { child, port, lines, _pki: pki }, client))
}

fn url(n: &Node, path: &str) -> Url {
    Url::parse(&format!("https://localhost:{}{path}", n.port)).unwrap()
}

#[test]
fn a_server_that_says_goaway_for_every_connection_costs_two_connections_for_each_request() {
    let Some((node, mut client)) = start(r#"{"refuse":"goaway","log":true}"#) else { return };
    for i in 0..3 {
        assert!(client.get(&url(&node, &format!("/plain?n=1&i={i}"))).is_err());
    }
    let (conns, handled) = node.log();
    assert_eq!((conns, handled.len()), (6, 0), "{handled:?}");
}

#[test]
fn a_post_is_never_sent_to_a_server_that_refuses_it_more_than_twice() {
    let Some((node, mut client)) = start(r#"{"refuse":"goaway","log":true}"#) else { return };
    assert!(client.post(&url(&node, "/upload"), &[], &[7u8; 1000]).is_err());
    let (conns, handled) = node.log();
    assert_eq!((conns, handled.len()), (2, 0), "{handled:?}");
}

#[test]
fn a_server_that_refuses_every_stream_gets_one_connection() {
    let Some((node, mut client)) = start(r#"{"refuse":"rst","log":true}"#) else { return };
    assert!(client.get(&url(&node, "/plain?n=1")).is_err());
    assert!(client.get(&url(&node, "/plain?n=1")).is_err());
    let (conns, handled) = node.log();
    assert_eq!((conns, handled.len()), (1, 0), "{handled:?}");
}

#[test]
fn a_session_that_dies_in_the_middle_of_a_load_costs_one_new_connection() {
    let Some((node, mut client)) = start(r#"{"log":true}"#) else { return };
    assert_eq!(client.get(&url(&node, "/plain?n=1")).unwrap().status, 200);
    let workers = client.fork();
    let slow: Vec<_> = (0..4)
        .map(|i| {
            let u = url(&node, &format!("/slow?ms=300&n={}", 100 + i));
            workers.spawn(move |c| c.get(&u).map(|r| (r.status, r.body.len())).map_err(|e| e.to_string()))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    // The server destroys the session: no GOAWAY, the socket closes. A GET runs again on a new connection.
    assert_eq!(client.get(&url(&node, "/die")).unwrap().body, b"ok");
    for (i, t) in slow.into_iter().enumerate() {
        assert_eq!(t.wait().unwrap(), Ok((200, 100 + i)), "request {i}");
    }
    let (conns, _) = node.log();
    assert_eq!(conns, 2);
}

#[test]
fn a_post_on_a_session_that_dies_is_not_sent_again() {
    let Some((node, mut client)) = start(r#"{"log":true}"#) else { return };
    assert_eq!(client.get(&url(&node, "/plain?n=1")).unwrap().status, 200);
    let workers = client.fork();
    let u = url(&node, "/slow?ms=300&n=5");
    let post = workers.spawn(move |c| c.post(&u, &[], &[1u8; 100]).map(|r| r.status).map_err(|e| e.to_string()));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(client.get(&url(&node, "/die")).unwrap().body, b"ok");
    assert!(post.wait().unwrap().is_err(), "a POST that may have reached the server must not run again");
    let (_, handled) = node.log();
    assert_eq!(handled.iter().filter(|h| h.starts_with("POST /slow")).count(), 1, "{handled:?}");
}
