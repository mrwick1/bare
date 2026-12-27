//! With a proxy, a target that never answers the CONNECT holds its own slots, not the slots of the proxy for other targets. The proxy
//! endpoint holds slots only while DNS and TCP run. A proxy that dies or is slow during set-up gives every slot back.
//! `BARE_PROXY` is fixed for a process, so each scenario runs in a child process (`GATE_PROXY` is set there).
#![cfg(target_os = "linux")]
use bare_net::http::Client;
use bare_url::Url;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);

fn head(s: &mut TcpStream) -> String {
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

fn get(host: &str) -> Url {
    Url::parse(&format!("https://{host}/")).unwrap()
}

/// Run `child` in a new process of this test binary with `BARE_PROXY` set to a proxy that runs `serve` in a thread for each connection.
/// Gives the most connections that the proxy had open at once.
fn run(test: &str, serve: impl Fn(TcpStream) + Send + Sync + 'static) -> usize {
    let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = proxy.local_addr().unwrap().port();
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (n, m) = (now.clone(), most.clone());
    let serve = Arc::new(serve);
    std::thread::spawn(move || {
        for s in proxy.incoming().flatten() {
            let (serve, n, m) = (serve.clone(), n.clone(), m.clone());
            std::thread::spawn(move || {
                m.fetch_max(n.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                serve(s);
                n.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("GATE_PROXY", "1")
        .env("BARE_PROXY", format!("http://127.0.0.1:{port}"))
        .status()
        .unwrap();
    assert!(status.success(), "{test}");
    most.load(Ordering::SeqCst)
}

#[test]
fn a_dead_target_behind_a_proxy_does_not_stop_another_target() {
    if std::env::var_os("GATE_PROXY").is_some() {
        let client = Client::new();
        // Two requests each for two dead targets fill their own slots.
        let _stuck: Vec<_> = ["dead-a.test", "dead-b.test", "dead-a.test", "dead-b.test"].into_iter().map(|h| client.spawn(move |c| c.get(&get(h)).is_ok())).collect();
        let (tx, rx) = mpsc::channel();
        std::thread::sleep(Duration::from_millis(200));
        client.spawn(move |c| tx.send(c.get(&get("live.test")).err().map(|e| e.to_string())).unwrap());
        let text = rx.recv_timeout(LIMIT).expect("a live target waited for the dead ones").expect("the proxy refuses");
        assert!(text.contains("502"), "{text}");
        return;
    }
    run("a_dead_target_behind_a_proxy_does_not_stop_another_target", |mut s| {
        // A dead target: the proxy never answers. A live one: the proxy refuses at once.
        if head(&mut s).contains("dead-") {
            std::thread::sleep(Duration::from_secs(60));
        } else {
            s.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").ok();
        }
    });
}

#[test]
fn a_proxy_that_dies_during_set_up_gives_back_every_slot() {
    if std::env::var_os("GATE_PROXY").is_some() {
        let client = Client::new();
        // Two waves of requests for three targets. The proxy closes each connection after the CONNECT: every request ends with an error.
        for _ in 0..2 {
            let tasks: Vec<_> = (0..9).map(|i| client.spawn(move |c| c.get(&get(&format!("t{}.test", i % 3))).is_err())).collect();
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || tasks.into_iter().for_each(|t| tx.send(t.wait()).unwrap()));
            for _ in 0..9 {
                assert_eq!(rx.recv_timeout(LIMIT).expect("a request waited for a slot that was never given back"), Some(true));
            }
        }
        return;
    }
    run("a_proxy_that_dies_during_set_up_gives_back_every_slot", |mut s| drop(head(&mut s)));
}

#[test]
fn a_slow_proxy_does_not_hold_the_slots_of_the_proxy_while_it_answers_the_connect() {
    if std::env::var_os("GATE_PROXY").is_some() {
        let client = Client::new();
        // Two requests for each of three targets: the slots of each target allow all six CONNECTs at once.
        let tasks: Vec<_> = (0..6).map(|i| client.spawn(move |c| c.get(&get(&format!("t{}.test", i % 3))).err().map(|e| e.to_string()))).collect();
        for t in tasks {
            assert!(t.wait().unwrap().unwrap().contains("502"));
        }
        return;
    }
    let most = run("a_slow_proxy_does_not_hold_the_slots_of_the_proxy_while_it_answers_the_connect", |mut s| {
        drop(head(&mut s));
        std::thread::sleep(Duration::from_millis(300));
        s.write_all(b"HTTP/1.1 502 Bad Gateway\r\n\r\n").ok();
    });
    // The first set-up of a new https target runs alone, so at most one CONNECT is open for each target at the start: three, more than the two
    // slots of the proxy. After it, a second one for each target can follow.
    assert!(most > 2, "{most} CONNECTs open at once: the proxy slots were held during the tunnel");
}
