//! `open data:...` through the stdio server (`docs/internal/design-opaque-documents.md`, PR b): a URL with spaces, quotes and a `#` opens as one
//! page (a `#` inside the page is written `%23`: the first `#` starts the fragment), the style of the page applies, and the receipt does not hold the payload.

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

    /// The text of the reply and whether the call was an error.
    fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"] == true)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn open_of_a_data_url_with_spaces_quotes_and_a_hash_opens_the_page() {
    let mut s = Server::start();
    let url = "data:text/html,<style>%23a::before{content:\"X\"}</style><div id=a title=\"two words\">y z</div>#frag";
    let (rep, error) = s.tool("open", json!({"url": url, "snapshot": true, "on_nav": "outline"}));
    assert!(!error, "{rep}");
    assert!(!rep.contains("redirected"), "{rep}");
    assert!(!rep.contains("<style>"), "the receipt holds the payload: {rep}");
    let (before, error) = s.tool("eval", json!({"js": "getComputedStyle(a, '::before').content"}));
    assert!(!error && before == "\"X\"", "{before}");
    let (href, error) = s.tool("eval", json!({"js": "location.href === " .to_string() + &serde_json::to_string(url).unwrap() + " && location.origin"}));
    assert!(!error && href == "null", "{href}");
}

#[test]
fn open_of_a_data_url_that_is_not_a_page_fails_with_the_reason() {
    let mut s = Server::start();
    let (rep, error) = s.tool("open", json!({"url": "data:text/html;base64,@@@"}));
    assert!(error && rep.contains("base64"), "{rep}");
    let (rep, error) = s.tool("open", json!({"url": "data:application/zip,PK"}));
    assert!(error && rep.contains("download"), "{rep}");
}
