//! The content of an iframe with `srcdoc` for an agent: `snapshot`, `find`, `read` and `act` work on it as on any frame. Offline and headless: the
//! page is a file that a loopback server gives.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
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

    /// The text of a call, and whether it failed.
    fn call(&mut self, name: &str, args: Value) -> (String, bool) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"] == true)
    }

    fn tool(&mut self, name: &str, args: Value) -> String {
        let (text, err) = self.call(name, args);
        assert!(!err, "{name}: {text}");
        text
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A loopback server that gives `html` for each request. Gives its origin.
fn serve(html: &'static str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let (mut head, mut b) = (Vec::new(), [0u8; 1]);
            while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                head.push(b[0]);
            }
            let _ = write!(c, "HTTP/1.1 200 X\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}", html.len());
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// The ref of the first line that has `want`.
fn ref_of(snap: &str, want: &str) -> String {
    let line = snap.lines().find(|l| l.contains(want)).unwrap_or_else(|| panic!("no {want} in {snap}"));
    line.trim_start().trim_start_matches('[').split(']').next().unwrap().to_string()
}

#[test]
fn an_agent_reads_and_fills_a_srcdoc_form() {
    let origin = serve("<!doctype html><title>t</title><iframe title=Pay srcdoc=\"<p>Card form</p><label>Card name <input></label><button onclick='document.querySelector(&quot;p&quot;).textContent = &quot;Paid by &quot; + document.querySelector(&quot;input&quot;).value'>Pay now</button>\"></iframe><iframe title=Safe sandbox srcdoc=\"<p>Mail text</p>\"></iframe>");
    let mut s = Server::start();
    s.tool("open", json!({"session": "t", "url": origin}));
    let top = s.tool("snapshot", json!({"session": "t", "frames": "all"}));
    assert!(top.contains("iframe \"Pay\" (frame=f1)") && top.contains("iframe \"Safe\" (frame=f2)"), "{top}");
    let safe = s.tool("read", json!({"session": "t", "frame": "f2"}));
    assert!(safe.contains("Mail text"), "{safe}");
    s.tool("act", json!({"session": "t", "op": "fill", "ref": ref_of(&top, "textbox \"Card name\""), "text": "Ann", "snapshot": false}));
    let snap = s.tool("snapshot", json!({"session": "t", "frame": "f1"}));
    assert!(snap.contains("= \"Ann\""), "{snap}");
    s.tool("act", json!({"session": "t", "op": "click", "ref": ref_of(&snap, "button \"Pay now\""), "snapshot": false}));
    let read = s.tool("read", json!({"session": "t", "frame": "f1"}));
    assert!(read.contains("Paid by Ann"), "{read}");
}
