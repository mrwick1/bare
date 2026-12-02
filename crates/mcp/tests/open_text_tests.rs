//! The `open` tool text names the URL schemes that work (`docs/internal/design-opaque-documents.md`, PR e).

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
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{line}");
        reply
    }

}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_open_tool_names_the_schemes_that_work_and_the_setting_for_file() {
    let mut s = Server::start();
    let r = s.ask("tools/list", json!({}));
    let open = r["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "open").unwrap().clone();
    let text = open["description"].as_str().unwrap();
    for word in ["http(s)", "about:blank", "data:", "%23", "file:", "--file-root", "BARE_FILE_ROOT"] {
        assert!(text.contains(word), "{word} is missing: {text}");
    }
    let url = open["inputSchema"]["properties"]["url"]["description"].as_str().unwrap();
    assert!(url.contains("about:blank") && url.contains("BARE_FILE_ROOT"), "{url}");
}
