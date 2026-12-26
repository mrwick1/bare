//! `tools/list` shows the core tools and `more_tools` until `more_tools` runs; `BARE_MCP_TOOLS=all` shows every tool from the start.
//! A hidden tool still runs when it is called by name.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    fn start(all: bool) -> Server {
        let mut command = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
        command.env_remove("BARE_MCP_TOOLS");
        if all {
            command.env("BARE_MCP_TOOLS", "all");
        }
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Server { child, stdin, stdout }
    }

    fn send(&mut self, id: u64, method: &str, params: Value) {
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).unwrap();
    }

    fn line(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn names(&mut self, id: u64) -> Vec<String> {
        self.send(id, "tools/list", json!({}));
        let r = self.line();
        r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const CORE: [&str; 14] = ["open", "step", "save_state", "ensure_session", "close", "snapshot", "act", "find", "read", "links", "eval", "downloads", "profiles", "more_tools"];

#[test]
fn the_list_starts_with_the_core_tools_and_more_tools() {
    let mut s = Server::start(false);
    s.send(1, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}));
    assert_eq!(s.line()["result"]["capabilities"]["tools"]["listChanged"], true);
    assert_eq!(s.names(2), CORE);
}

#[test]
fn more_tools_sends_list_changed_then_names_and_lists_every_tool() {
    let mut s = Server::start(false);
    s.send(1, "tools/call", json!({"name": "more_tools", "arguments": {}}));
    let first = s.line();
    assert_eq!(first["method"], "notifications/tools/list_changed", "{first}");
    assert!(first.get("id").is_none(), "{first}");
    let reply = s.line();
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    for tool in ["run_steps", "route", "network", "emulate", "screenshot", "sessions"] {
        assert!(text.contains(&format!("{tool}: ")), "{tool} is not named: {text}");
    }
    let names = s.names(2);
    assert!(names.contains(&"route".to_string()) && names.contains(&"open".to_string()), "{names:?}");
    assert!(!names.contains(&"more_tools".to_string()), "{names:?}");
    assert_eq!(names.len(), 24);
}

#[test]
fn with_bare_mcp_tools_all_the_list_has_every_tool_from_the_start() {
    let mut s = Server::start(true);
    let names = s.names(1);
    assert_eq!(names.len(), 24);
    assert!(!names.contains(&"more_tools".to_string()), "{names:?}");
}

#[test]
fn a_hidden_tool_runs_when_called_by_name() {
    let mut s = Server::start(false);
    s.send(1, "tools/call", json!({"name": "sessions", "arguments": {}}));
    let reply = s.line();
    assert!(reply["result"]["isError"] != true, "{reply}");
}
