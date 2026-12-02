//! A repeat `snapshot` of an unchanged page says `no change`; `full`, another mode or a changed page gives the outline.
//! Offline and headless, against a data: page.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    fn start() -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut s = Server { child, stdin, stdout, id: 0 };
        s.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        writeln!(s.stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
        s
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})).unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn call(&mut self, name: &str, args: Value) -> (bool, String) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["isError"] == true, r["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    fn tool(&mut self, name: &str, args: Value) -> String {
        let (err, text) = self.call(name, args);
        assert!(!err, "{text}");
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const PAGE: &str = "data:text/html,<!doctype html><title>T</title><body><h1>Repeat</h1><button%20id=b%20onclick=\"document.body.append('Added%20text')\">Go</button><a%20href=%23x>Link</a></body>";

fn ref_of(out: &str, name: &str) -> String {
    let line = out.lines().find(|l| l.contains(name)).unwrap_or_else(|| panic!("no {name} in {out}"));
    line.split(['[', ']']).nth(1).unwrap().to_string()
}

#[test]
fn repeat_of_an_unchanged_page_gives_no_change() {
    let mut s = Server::start();
    s.tool("open", json!({"url": PAGE, "session": "r"}));
    let first = s.tool("snapshot", json!({"session": "r"}));
    assert!(first.contains("[e") && first.contains("doc: d"), "{first}");
    let again = s.tool("snapshot", json!({"session": "r"}));
    assert!(again.starts_with("no change (d"), "{again}");
    assert!(again.ends_with("pass full: true for the outline"), "{again}");
    // Refs of the first outline still work.
    let b = ref_of(&first, "\"Go\"");
    let (err, out) = s.call("act", json!({"session": "r", "op": "click", "ref": b, "snapshot": false}));
    assert!(!err && out.starts_with("ok"), "{out}");
    // The click changed the page.
    let after = s.tool("snapshot", json!({"session": "r"}));
    assert!(after.contains("[e") && !after.starts_with("no change"), "{after}");
}

#[test]
fn full_and_other_arguments_give_the_outline() {
    let mut s = Server::start();
    s.tool("open", json!({"url": PAGE, "session": "f"}));
    s.tool("snapshot", json!({"session": "f"}));
    let full = s.tool("snapshot", json!({"session": "f", "full": true}));
    assert!(full.contains("[e") && !full.starts_with("no change"), "{full}");
    let all = s.tool("snapshot", json!({"session": "f", "mode": "all"}));
    assert!(all.contains("[e") && !all.starts_with("no change"), "{all}");
    let back = s.tool("snapshot", json!({"session": "f"}));
    assert!(back.contains("[e") && !back.starts_with("no change"), "{back}");
}

#[test]
fn eval_change_gives_the_outline() {
    let mut s = Server::start();
    s.tool("open", json!({"url": PAGE, "session": "e"}));
    s.tool("snapshot", json!({"session": "e"}));
    s.tool("eval", json!({"session": "e", "js": "document.querySelector('h1').textContent = 'Other'"}));
    let out = s.tool("snapshot", json!({"session": "e"}));
    assert!(out.contains("Other") && !out.starts_with("no change"), "{out}");
}
