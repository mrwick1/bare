//! Section 11.6 of `design-shared-profiles.md`: ten agents start at once and one host serves them. An agent that arrives while the host ends
//! gets a working session. The host ends after its last agent.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Env, alive};
use std::time::{Duration, Instant};

/// Wait for a condition, with a limit. A test has no event to wait for when a process ends.
fn until(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    f()
}

#[test]
fn ten_clients_start_at_once_and_one_host_serves_them() {
    let env = Env::new("ten").with_idle(5000);
    let go = std::sync::Arc::new(std::sync::Barrier::new(10));
    let threads: Vec<_> = (0..10).map(|i| {
        let mut c = env.client(None);
        let go = go.clone();
        std::thread::spawn(move || {
            go.wait();
            c.initialize();
            let r = c.open("main", None, &format!("data:text/html,<title>t{i}</title>"));
            assert!(r.starts_with("ok"), "{r}");
            assert!(c.eval("main", "document.title").contains(&format!("t{i}")));
            c
        })
    }).collect();
    let clients: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let hosts = env.host_pids();
    assert_eq!(hosts.len(), 1, "one host for ten clients: {hosts:?}");
    assert_eq!(env.lock_pid(), Some(hosts[0]));
    drop(clients);
}

#[test]
fn a_client_that_arrives_while_the_host_ends_gets_a_working_session() {
    let env = Env::new("end").with_idle(120);
    // The host ends 120 ms after the last client. Arrive before, at and after that time.
    for wait in (60..=240).step_by(15) {
        let mut a = env.client(None);
        assert!(a.open("main", None, "data:text/html,<title>a</title>").starts_with("ok"));
        drop(a);
        std::thread::sleep(Duration::from_millis(wait));
        let mut b = env.client(None);
        let r = b.open("main", None, "data:text/html,<title>b</title>");
        assert!(r.starts_with("ok"), "after {wait} ms: {r}");
        assert!(b.eval("main", "document.title").contains('b'), "after {wait} ms");
    }
}

#[test]
fn the_host_ends_after_its_last_client_and_removes_its_socket() {
    let env = Env::new("idle").with_idle(200);
    let mut a = env.client(None);
    a.open("main", None, "data:text/html,<p>x</p>");
    let host = env.lock_pid().expect("a host");
    assert!(alive(host));
    drop(a);
    assert!(until(Duration::from_secs(10), || !alive(host)), "the host is still alive");
    assert!(env.host_pids().is_empty());
    let socket_left = std::fs::read_dir(env.socket_dir()).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "sock"));
    assert!(!socket_left, "the socket file is still there");
}
