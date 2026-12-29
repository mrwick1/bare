//! Section 8.2 and 8.5 of `design-shared-profiles.md` through real processes: `--host-status`, `--host-stop`, and `open` with low memory.
#![cfg(target_os = "linux")] // The shared host is Linux only.
#[path = "host_common/mod.rs"]
mod common;
use common::{Client, Env, alive, site};
use serde_json::json;
use std::process::Command;

fn flag(env: &Env, flag: &str) -> (String, bool) {
    let out = env.command(None).arg(flag).output().unwrap();
    (String::from_utf8_lossy(&out.stdout).into_owned(), out.status.success())
}

#[test]
fn host_status_names_the_version_the_clients_the_memory_and_how_the_host_started() {
    let env = Env::new("status");
    let (text, ok) = flag(&env, "--host-status");
    assert!(!ok && text.contains("no host"), "{text}");
    let (mut a, mut b) = (env.client(None), env.client(None));
    a.open("main", None, "data:text/html,<p>a</p>");
    b.open("main", None, "data:text/html,<p>b</p>");
    let (text, ok) = flag(&env, "--host-status");
    assert!(ok, "{text}");
    for want in [concat!("version: ", env!("CARGO_PKG_VERSION")), "clients: 2", "memory: ", "started: systemd"] {
        assert!(text.contains(want), "{want} not in {text}");
    }
    assert!(text.contains(&format!("pid: {}", env.lock_pid().unwrap())), "{text}");
}

#[test]
fn host_stop_writes_the_profiles_and_ends_the_host() {
    let (env, site) = (Env::new("stop"), site());
    let mut a = env.client(None);
    a.open("main", Some("work"), &format!("{}/set?v=stopped", site.origin));
    let host = env.lock_pid().unwrap();
    let (text, ok) = flag(&env, "--host-stop");
    assert!(ok, "{text}");
    // The command returns when the host closed its socket; the kernel needs a moment to end the process.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while alive(host) && std::time::Instant::now() < end {
        std::thread::yield_now();
    }
    assert!(!alive(host), "the host is still alive");
    assert!(env.host_pids().is_empty());
    let (text, ok) = flag(&env, "--host-stop");
    assert!(!ok && text.contains("no host"), "{text}");
    // The profile is on disk: a new process (no host) reads it.
    let mut own = Client::from({
        let mut c = env.command(None);
        c.env_remove("BARE_MCP_HOST");
        c
    });
    own.open("main", Some("work"), &format!("{}/echo", site.origin));
    assert_eq!(site.cookies.lock().unwrap().last().unwrap(), "c=stopped");
}

#[test]
fn open_is_refused_when_free_memory_is_low_and_other_tools_still_work() {
    let env = Env::new("lowmem");
    let mut a = Client::from({
        let mut c = env.command(None);
        c.env("BARE_MCP_HOST_MEM_KIB", "1000");
        c
    });
    let (text, err) = a.try_call("open", json!({"url": "data:text/html,<p>x</p>", "session": "main", "profile_mode": "memory", "timeout_ms": 5000}));
    assert!(err && text.contains("memory") && text.contains("1000"), "{text}");
    let (text, err) = a.try_call("sessions", json!({}));
    assert!(!err, "{text}");
    assert!(env.host_pids().len() == 1);
    let _ = Command::new("true").status();
}
