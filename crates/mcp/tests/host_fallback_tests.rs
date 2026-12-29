//! Section 8.4 of `design-shared-profiles.md` through real processes: a client that the host cannot serve uses its own process and says
//! why in the `open` receipt. The peer check with a second user is not tested here: one user cannot make a socket peer of another user.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Client, Env};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};

fn socket(env: &Env) -> std::os::unix::net::UnixStream {
    let path = std::fs::read_dir(env.socket_dir()).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "sock")).expect("a socket");
    std::os::unix::net::UnixStream::connect(path).unwrap()
}

#[test]
fn file_root_gives_an_own_process_and_no_host() {
    let env = Env::new("froot");
    let mut c = Client::from({
        let mut cmd = env.command(None);
        cmd.arg("--file-root").arg(&env.root);
        cmd
    });
    let r = c.open("main", None, "data:text/html,<title>x</title>");
    assert!(r.starts_with("ok") || r.contains("\"ok\":true"), "{r}");
    assert!(env.host_pids().is_empty(), "a host started for a client with --file-root");
}

#[test]
fn an_unknown_bare_variable_gives_an_own_process_and_no_host() {
    let env = Env::new("unknownvar");
    let mut c = Client::from({
        let mut cmd = env.command(None);
        cmd.env("BARE_FIND_DEBUG", "1");
        cmd
    });
    let r = c.open("main", None, "data:text/html,<title>x</title>");
    assert!(!r.contains("host:"), "an own process is silent: {r}");
    assert!(env.host_pids().is_empty());
}

#[test]
fn a_client_with_another_time_zone_uses_its_own_process_and_the_receipt_says_so() {
    let env = Env::new("tz");
    let mut a = env.client(None);
    assert!(a.open("main", None, "data:text/html,<title>a</title>").contains("ok"));
    let mut b = Client::from({
        let mut cmd = env.command(None);
        cmd.env("TZ", "Asia/Kolkata");
        cmd
    });
    let r = b.call("open", json!({"url": "data:text/html,<title>b</title>", "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
    assert!(r.contains("host: not used:") && r.contains("time zone"), "{r}");
    // A works on, and B is not a client of the host.
    assert_eq!(env.host_pids().len(), 1);
    assert!(a.eval("main", "document.title").contains('a'));
}

#[test]
fn a_hello_with_another_protocol_is_refused_with_the_reason() {
    let env = Env::new("proto");
    let mut a = env.client(None);
    a.open("main", None, "data:text/html,<p>x</p>");
    let mut s = socket(&env);
    writeln!(s, "{}", json!({"protocol": 99, "version": "x", "cwd": null, "wayland": null, "tz": null, "tools": null, "snapshot_mode": null})).unwrap();
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line).unwrap();
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["ok"], false, "{line}");
    assert!(v["error"].as_str().unwrap().contains("protocol"), "{line}");
}

#[test]
fn a_window_on_another_display_than_the_host_is_refused_and_no_window_opens() {
    let env = Env::new("wayland");
    let with = |display: &str| {
        let mut cmd = env.command(None);
        cmd.env("WAYLAND_DISPLAY", display);
        Client::from(cmd)
    };
    let mut a = with("wayland-bare-test-a");
    assert!(a.open("main", None, "data:text/html,<p>a</p>").contains("ok"));
    let mut b = with("wayland-bare-test-b");
    let (r, err) = b.try_call("open", json!({"url": "data:text/html,<p>b</p>", "session": "main", "profile_mode": "memory", "window": true, "timeout_ms": 5000}));
    assert!(err && r.contains("another display"), "{r}");
}
