//! `open` on a profile that another session of the same server holds joins it. Another process is refused, and the error gives the next step.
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
        assert_eq!(reply["id"], self.id, "{reply}");
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}
fn page(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", b"<!doctype html><body><p>x</p></body>".to_vec())
}

#[test]
fn a_second_session_joins_the_profile_and_another_process_is_refused_with_the_next_step() {
    let url = common::serve_route(page);
    let dir = std::env::temp_dir().join(format!("bare-mcp-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Server::start(&dir);
    let (r, err) = s.call("open", json!({"url": format!("{url}/"), "session": "a", "profile": "work", "timeout_ms": 2000}));
    assert!(!err, "{r}");
    // A session of the same process shares the profile.
    let (r, err) = s.call("open", json!({"url": format!("{url}/"), "session": "b", "profile": "work", "timeout_ms": 2000}));
    assert!(!err, "{r}");
    // Another process does not: the error names the holder and the way out.
    let mut other = Server::start(&dir);
    let (r, err) = other.call("open", json!({"url": format!("{url}/"), "session": "c", "profile": "work", "timeout_ms": 2000}));
    assert!(err, "{r}");
    assert!(r.contains("in use by process") && r.contains("profile_mode memory"), "{r}");
    let (r, err) = s.call("snapshot", json!({"session": "a"}));
    assert!(!err, "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}
