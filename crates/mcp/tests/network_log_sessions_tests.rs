//! The `network` list of a session holds only the requests that this session made, also when two sessions run in one server.
#[path = "../../drive/tests/common/mod.rs"]
mod common;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static B_SEEN: AtomicBool = AtomicBool::new(false);

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_MCP_TOOLS", "all").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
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

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    if target.starts_with("/b/only-b") {
        B_SEEN.store(true, Ordering::SeqCst);
        return (200, "text/plain", b"b".to_vec());
    }
    if target.starts_with("/b/") {
        return (200, "text/html", b"<!doctype html><body><p>b</p><script>setTimeout(function(){ fetch('/b/only-b') }, 200)</script></body>".to_vec());
    }
    (200, "text/html", b"<!doctype html><body><p>a</p></body>".to_vec())
}

#[test]
fn a_session_lists_only_its_own_requests() {
    let base = common::serve_route(route);
    let mut s = Server::start();
    let (r, err) = s.call("open", json!({"url": format!("{base}/a/"), "session": "A", "profile_mode": "memory", "timeout_ms": 3000}));
    assert!(!err, "{r}");
    let (r, err) = s.call("open", json!({"url": format!("{base}/b/"), "session": "B", "profile_mode": "memory", "timeout_ms": 3000}));
    assert!(!err, "{r}");
    let end = Instant::now() + Duration::from_secs(10);
    while !B_SEEN.load(Ordering::SeqCst) {
        assert!(Instant::now() < end, "the page of B never made its request");
        std::thread::sleep(Duration::from_millis(20));
    }
    // A runs a step after the request of B is done.
    let (r, err) = s.call("snapshot", json!({"session": "A"}));
    assert!(!err, "{r}");
    let all = json!({"failed_only": false, "since_last": false});
    let ask = |s: &mut Server, session: &str| {
        let mut a = all.clone();
        a["session"] = json!(session);
        s.call("network", a).0
    };
    let a = ask(&mut s, "A");
    assert!(!a.contains("/b/only-b"), "A lists a request of B: {a}");
    let b = ask(&mut s, "B");
    assert!(b.contains("/b/only-b"), "B lost its request: {b}");
}
