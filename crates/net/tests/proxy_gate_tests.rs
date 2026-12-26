//! With a proxy, a target that never answers the CONNECT holds its own slots, not the slots of the proxy for other targets.
//! `BARE_PROXY` is fixed for a process, so the scenario runs in a child process.
#![cfg(target_os = "linux")]
use bare_net::http::Client;
use bare_url::Url;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);

fn line(s: &mut TcpStream) -> String {
    let mut b = Vec::new();
    while !b.ends_with(b"\r\n\r\n") {
        let mut c = [0];
        if s.read_exact(&mut c).is_err() {
            break;
        }
        b.push(c[0]);
    }
    String::from_utf8_lossy(&b).into_owned()
}

#[test]
fn a_dead_target_behind_a_proxy_does_not_stop_another_target() {
    if let Ok(proxy) = std::env::var("GATE_PROXY") {
        let client = Client::new();
        let get = |host: &str| Url::parse(&format!("https://{host}/")).unwrap();
        // Two requests each for two dead targets fill their own slots.
        let _stuck: Vec<_> = ["dead-a.test", "dead-b.test", "dead-a.test", "dead-b.test"].into_iter().map(|h| client.spawn(move |c| c.get(&get(h)).is_ok())).collect();
        let (tx, rx) = mpsc::channel();
        std::thread::sleep(Duration::from_millis(200));
        client.spawn(move |c| tx.send(c.get(&get("live.test")).err().map(|e| e.to_string())).unwrap());
        let text = rx.recv_timeout(LIMIT).expect("a live target waited for the dead ones").expect("the proxy refuses");
        assert!(text.contains("502"), "{text} ({proxy})");
        return;
    }
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = proxy.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in proxy.incoming().flatten() {
            std::thread::spawn(move || {
                // A dead target: the proxy never answers. A live one: the proxy refuses at once.
                if line(&mut s).contains("dead-") {
                    std::thread::sleep(Duration::from_secs(60));
                } else {
                    s.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").ok();
                }
            });
        }
    });
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_dead_target_behind_a_proxy_does_not_stop_another_target", "--nocapture"])
        .env("GATE_PROXY", format!("http://127.0.0.1:{port}"))
        .env("BARE_PROXY", format!("http://127.0.0.1:{port}"))
        .status()
        .unwrap();
    assert!(status.success());
}
