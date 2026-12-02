//! `bare-drive --suite DIR [--retries N]`: a failed test runs again once in a new worker. A pass on the retry is `flaky` and keeps the first
//! failure; a test that fails every time runs twice and fails; `--retries 0` runs it once; a step file that does not parse is not retried.

use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

/// `/flaky` shows `first` on its first request and `ok` after; `/never` always shows `no`. The server counts the requests of each path.
fn serve() -> (String, Arc<Mutex<HashMap<String, usize>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let hits: Arc<Mutex<HashMap<String, usize>>> = Default::default();
    let shared = hits.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let hits = shared.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                let nth = {
                    let mut h = hits.lock().unwrap();
                    let c = h.entry(path.clone()).or_insert(0);
                    *c += 1;
                    *c
                };
                let body = match (path.as_str(), nth) {
                    ("/flaky", 1) => "<h1>first</h1>",
                    ("/flaky", _) => "<h1>ok</h1>",
                    _ => "<h1>no</h1>",
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            });
        }
    });
    (base, hits)
}

fn suite(tag: &str, tests: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-suite-retry-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in tests {
        std::fs::write(dir.join(format!("{name}.steps")), text).unwrap();
    }
    dir
}

fn run(dir: &Path, base: &str, extra: &[&str]) -> (Value, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_bare-drive"))
        .args(["--quiet", "--suite"])
        .arg(dir)
        .args(["--workers", "1", "--timeout", "600", "--test-timeout", "40000", "--var"])
        .arg(format!("BASE={base}"))
        .arg("--out")
        .arg(dir.join("out"))
        .args(extra)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    (serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text} {}", String::from_utf8_lossy(&out.stderr))), out.status.code().unwrap_or(-1))
}

fn row<'a>(j: &'a Value, name: &str) -> &'a Value {
    j["results"].as_array().unwrap().iter().find(|r| r["test"] == name).unwrap_or_else(|| panic!("no row {name}: {j}"))
}

const FLAKY: &str = "open ${BASE}/flaky\nexpect css=\"h1\" text=\"ok\"\n";
const NEVER: &str = "open ${BASE}/never\nexpect css=\"h1\" text=\"ok\"\n";

#[test]
fn a_test_that_passes_on_the_retry_is_flaky_and_keeps_its_first_failure() {
    let (base, _) = serve();
    let dir = suite("flaky", &[("a-flaky", FLAKY)]);
    let (j, code) = run(&dir, &base, &[]);
    assert_eq!((code, j["passed"].clone(), j["failed"].clone(), j["ok"].clone()), (0, 1.into(), 0.into(), true.into()), "{j}");
    let r = row(&j, "a-flaky");
    assert_eq!((r["ok"].clone(), r["flaky"].clone(), r["first_failure"]["kind"].clone()), (true.into(), true.into(), "expect".into()), "{j}");
}

#[test]
fn a_test_that_always_fails_runs_twice_and_fails() {
    let (base, hits) = serve();
    let dir = suite("never", &[("a-never", NEVER)]);
    let (j, code) = run(&dir, &base, &[]);
    assert_eq!((code, j["failed"].clone()), (1, 1.into()), "{j}");
    let r = row(&j, "a-never");
    assert!(r["ok"] == false && r.get("flaky").is_none() && r["failure"]["kind"] == "expect", "{j}");
    assert_eq!(hits.lock().unwrap()["/never"], 2);
}

#[test]
fn retries_zero_runs_a_failed_test_once() {
    let (base, hits) = serve();
    let dir = suite("zero", &[("a-never", NEVER), ("b-flaky", FLAKY)]);
    let (j, code) = run(&dir, &base, &["--retries", "0"]);
    assert_eq!((code, j["passed"].clone(), j["failed"].clone()), (1, 0.into(), 2.into()), "{j}");
    assert_eq!(hits.lock().unwrap()["/never"], 1);
    assert_eq!(row(&j, "b-flaky")["ok"], false);
}

#[test]
fn a_step_file_that_does_not_parse_is_not_retried() {
    let (base, _) = serve();
    let dir = suite("parse", &[("a-bad", "this is not a step\n")]);
    let (j, code) = run(&dir, &base, &[]);
    assert_eq!(code, 1, "{j}");
    assert_eq!(row(&j, "a-bad")["failure"]["kind"], "steps", "{j}");
    // One worker ran the test: a retry would have started a second one.
    assert_eq!(j["worker_stats"].as_array().unwrap().len(), 1, "{j}");
}
