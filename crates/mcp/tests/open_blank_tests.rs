//! `open about:blank` through the stdio server (`docs/internal/design-opaque-documents.md`): the page opens with no network, `eval` fills it,
//! and a URL that no load can use fails at once with the schemes that work.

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
fn open_about_blank_opens_an_empty_page_that_a_script_can_fill() {
    let mut s = Server::start();
    let (rep, error) = s.tool("open", json!({"url": "about:blank", "snapshot": true, "on_nav": "outline"}));
    assert!(!error, "{rep}");
    assert!(!rep.contains("redirected"), "{rep}");
    let (href, error) = s.tool("eval", json!({"js": "location.href + ' ' + location.origin"}));
    assert!(!error && href == "about:blank null", "{href}");
    let (_, error) = s.tool("eval", json!({"js": "document.body.innerHTML = '<button>Hello</button>'"}));
    assert!(!error);
    let (snap, error) = s.tool("snapshot", json!({}));
    assert!(!error && snap.contains("Hello"), "{snap}");
    let (cookie, _) = s.tool("eval", json!({"js": "try { document.cookie } catch (e) { e.name }"}));
    assert_eq!(cookie, "SecurityError");
}

#[test]
fn open_of_a_scheme_that_no_load_can_use_names_the_schemes_that_work() {
    let mut s = Server::start();
    let (rep, error) = s.tool("open", json!({"url": "ftp://example.test/x"}));
    assert!(error && rep.contains("not an http(s) URL") && rep.contains("about:blank"), "{rep}");
}
