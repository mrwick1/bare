//! `run_steps` gives a short receipt by default, as `step`: a failure names its kind, line and message without the tick telemetry.
//! `report: true` gives the JSON report.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, id: 0 }
    }
    fn call(&mut self, args: Value) -> (String, bool) {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0", "id":self.id, "method":"tools/call", "params":{"name":"run_steps","arguments":args}})).unwrap();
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

const FAIL: &str = "open data:text/html,<button>Send</button><p%20role=status>x</p>\nclick role=button name=\"Send\"\nexpect role=status text=\"Hi\"";

#[test]
fn a_failed_run_gives_a_short_receipt_with_the_line() {
    let mut s = Server::start();
    let (r, _) = s.call(json!({"steps": FAIL, "timeout_ms": 1000}));
    assert!(r.starts_with("FAILED expect at line 3: "), "{r}");
    assert!(r.contains("capture: ") && !r.contains("ticks_over_16"), "{r}");
}

#[test]
fn a_passed_run_gives_ok() {
    let mut s = Server::start();
    let (r, error) = s.call(json!({"steps": "open data:text/html,<p>hi</p>\nexpect text=\"hi\" visible"}));
    assert!(!error && r.starts_with("ok ("), "{r}");
    assert!(!r.contains("out: "), "an empty out folder is removed: {r}");
}

#[test]
fn report_true_gives_the_json_report() {
    let mut s = Server::start();
    let (r, _) = s.call(json!({"steps": FAIL, "timeout_ms": 1000, "report": true}));
    let rep: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(rep["ok"], false, "{r}");
    assert_eq!(rep["failure"]["line"], 3, "{r}");
    assert!(rep.get("ticks").is_some(), "{r}");
}
