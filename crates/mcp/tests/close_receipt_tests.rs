//! `close` gives a short receipt by default (no cookie list of the profile); `report: true` gives the full report. `step` is compact
//! by default; `report: true` gives the JSON report with the tick telemetry.
#[path = "../../drive/tests/common/mod.rs"]
mod common;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start(data: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_DATA_DIR", data).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, id: 0 }
    }
    fn call(&mut self, name: &str, arguments: Value) -> (String, bool) {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0", "id":self.id, "method":"tools/call", "params":{"name":name,"arguments":arguments}})).unwrap();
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
fn page(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", b"<!doctype html><body><p>hi</p></body>".to_vec())
}
fn data_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("bare-close-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}
const SET3: &str = "document.cookie='new_a=1; path=/'; document.cookie='new_b=1; path=/'; document.cookie='new_c=1; path=/'; 'set'";

/// A first process leaves `old_one` and `old_two` in the default profile; a second one sets three cookies.
fn two_sessions(data: &std::path::Path, url: &str, close: Value) -> String {
    let mut s = Server::start(data);
    s.call("open", json!({"url": url, "timeout_ms": 2000}));
    s.call("eval", json!({"js": "document.cookie='old_one=1; path=/'; document.cookie='old_two=1; path=/'; 'set'"}));
    s.call("close", json!({}));
    drop(s);
    let mut s = Server::start(data);
    s.call("open", json!({"url": url, "timeout_ms": 2000}));
    s.call("eval", json!({"js": SET3}));
    let (r, err) = s.call("close", close);
    assert!(!err, "{r}");
    r
}

#[test]
fn close_gives_a_short_receipt_without_the_cookies_of_the_profile() {
    let data = data_dir("short");
    let r = two_sessions(&data, &common::serve_route(page), json!({}));
    assert!(r.chars().count() <= 128, "{} chars: {r}", r.chars().count());
    assert!(r.contains("3 cookies") && r.contains("profile default"), "{r}");
    assert!(!r.contains("old_one") && !r.contains("old_two"), "{r}");
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn close_report_true_gives_the_full_report() {
    let data = data_dir("full");
    let r = two_sessions(&data, &common::serve_route(page), json!({"report": true}));
    let v: Value = serde_json::from_str(&r).unwrap_or_else(|e| panic!("{e}: {r}"));
    let names: Vec<&str> = v["cookies"].as_array().unwrap().iter().filter_map(|c| c["name"].as_str()).collect();
    for n in ["new_a", "new_b", "new_c", "old_one", "old_two"] {
        assert!(names.contains(&n), "{n} missing: {r}");
    }
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn step_is_compact_by_default_and_report_gives_the_ticks() {
    let data = data_dir("step");
    let mut s = Server::start(&data);
    s.call("open", json!({"url": common::serve_route(page), "timeout_ms": 2000}));
    let steps = "cookie set s1 1\ncookie set s2 1";
    let (short, err) = s.call("step", json!({"steps": steps}));
    assert!(!err && short.starts_with("ok") && !short.contains("tick"), "{short}");
    let (full, err) = s.call("step", json!({"steps": steps, "report": true}));
    assert!(!err && full.contains("\"ticks\"") && full.contains("tick_max_ms"), "{full}");
    s.call("close", json!({}));
    let _ = std::fs::remove_dir_all(&data);
}
