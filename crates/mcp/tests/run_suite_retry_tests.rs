//! `run_suite`: a failed test runs again once (`retries`, default 1; 0 never) and a pass on the retry is named `flaky`. Each failed test gets a
//! `hint:` line, the same text that `step` gives for that failure kind.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, id: 0 }
    }
    fn suite(&mut self, args: Value) -> (String, bool) {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0", "id":self.id, "method":"tools/call", "params":{"name":"run_suite","arguments":args}})).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

/// `bare-drive` is the worker program of a suite, and `cargo test -p bare-mcp` does not build it: build it in the same target folder.
fn ensure_bare_drive() {
    let exe = std::path::PathBuf::from(env!("CARGO_BIN_EXE_bare-mcp"));
    if exe.with_file_name(format!("bare-drive{}", std::env::consts::EXE_SUFFIX)).is_file() {
        return;
    }
    let mut c = Command::new(std::env::var("CARGO").unwrap_or("cargo".into()));
    c.args(["build", "-p", "bare-drive"]);
    if exe.components().any(|p| p.as_os_str() == "release") {
        c.arg("--release");
    }
    assert!(c.status().unwrap().success());
}

/// `/flaky` shows `first` on its first request and `ok` after.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let hits: Arc<Mutex<usize>> = Default::default();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let hits = hits.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let nth = { let mut h = hits.lock().unwrap(); *h += 1; *h };
                let body = if nth == 1 { "<h1>first</h1>" } else { "<h1>ok</h1>" };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            });
        }
    });
    base
}

fn dir(tag: &str, tests: &[(&str, &str)]) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("bare-mcp-suite-retry-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for (n, t) in tests {
        std::fs::write(d.join(format!("{n}.steps")), t).unwrap();
    }
    d
}

#[test]
fn a_failed_test_gets_a_hint_line() {
    ensure_bare_drive();
    let d = dir("hint", &[("a-missing", "open data:text/html,<p>hi</p>\nclick role=button name=\"Nope\"\n")]);
    let (r, _) = Server::start().suite(json!({"dir": d.to_str().unwrap(), "workers": 1, "timeout_ms": 600}));
    assert!(r.starts_with("FAILED 0/1 passed"), "{r}");
    let (fail, hint) = (r.find("FAIL a-missing (step line 2, not_found)").unwrap_or_else(|| panic!("{r}")), r.find("\nhint: take a snapshot").unwrap_or_else(|| panic!("{r}")));
    assert!(hint > fail && !r[fail..hint].contains("\nFAIL "), "{r}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_test_that_passes_on_the_retry_is_named_flaky_and_retries_zero_turns_it_off() {
    ensure_bare_drive();
    let (base, steps) = (serve(), "open ${BASE}/flaky\nexpect css=\"h1\" text=\"ok\"\n");
    let d = dir("flaky", &[("a-flaky", steps)]);
    let mut s = Server::start();
    let (r, e) = s.suite(json!({"dir": d.to_str().unwrap(), "workers": 1, "timeout_ms": 600, "vars": {"BASE": base}}));
    assert!(!e && r.starts_with("ok 1/1 passed") && r.contains("\nflaky a-flaky (passed on retry; first failure at line 2, expect: "), "{r}");
    // The server now answers `ok` on every request, so use a new one for the run without a retry.
    let base = serve();
    let (r, _) = s.suite(json!({"dir": d.to_str().unwrap(), "workers": 1, "timeout_ms": 600, "vars": {"BASE": base}, "retries": 0}));
    assert!(r.starts_with("FAILED 0/1 passed") && !r.contains("passed on retry"), "{r}");
    let _ = std::fs::remove_dir_all(&d);
}
