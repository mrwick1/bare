//! `snapshot` with `since` sends only what changed after the revision that the last snapshot or act printed.
//! Offline and headless, against pages that a test serves on loopback.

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

/// Serve `pages` (path, html) on loopback; gives the origin.
fn serve(pages: Vec<(&'static str, String)>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut c in listener.incoming().flatten() {
            let (mut head, mut b) = (Vec::new(), [0u8; 1]);
            while !head.ends_with(b"\r\n\r\n") && c.read(&mut b).unwrap_or(0) == 1 {
                head.push(b[0]);
            }
            let path = String::from_utf8_lossy(&head).split(' ').nth(1).unwrap_or("/").to_string();
            let body = pages.iter().find(|(p, _)| *p == path).map_or("", |(_, h)| h.as_str());
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// 80 links and a button that renames the first one.
fn links_page() -> String {
    let links: String = (0..80).map(|i| format!("<li><a href=\"/p{i}\">Article number {i} about the news of the day</a></li>")).collect();
    format!("<!doctype html><title>Links</title><body><h1>News</h1><button onclick=\"document.querySelector('a').textContent='Renamed'\">Go</button><ul>{links}</ul></body>")
}

/// The `d1:3` of the last `doc: d1 rev 3` line, or of `no change (d1 rev 3)`.
fn since_of(out: &str) -> String {
    let line = out.lines().rev().find(|l| l.starts_with("doc: ") || l.starts_with("no change (d")).unwrap_or_else(|| panic!("no revision in {out}"));
    let mut w = line.trim_end_matches(')').split_whitespace().rev();
    let rev = w.next().unwrap();
    w.next();
    format!("{}:{rev}", w.next().unwrap().trim_start_matches('('))
}

fn open(s: &mut Server, base: &str) {
    s.tool("open", json!({"session": "t", "url": format!("{base}/"), "snapshot": false, "timeout_ms": 30000}));
}

#[test]
fn unchanged_page_is_one_short_line() {
    let base = serve(vec![("/", links_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let full = s.tool("snapshot", json!({"session": "t"}));
    assert!(full.len() > 4000, "the fixture outline is small: {}", full.len());
    let out = s.tool("snapshot", json!({"session": "t", "since": since_of(&full)}));
    assert!(out.starts_with("no change (d") && out.len() <= 200, "{out}");
    // The reply names the revision to send next.
    let again = s.tool("snapshot", json!({"session": "t", "since": since_of(&out)}));
    assert!(again.starts_with("no change (d"), "{again}");
}

#[test]
fn one_text_change_is_one_diff_line() {
    let base = serve(vec![("/", links_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let full = s.tool("snapshot", json!({"session": "t"}));
    let go = full.lines().find(|l| l.contains("button \"Go\"")).unwrap().split(['[', ']']).nth(1).unwrap().to_string();
    s.tool("act", json!({"session": "t", "op": "click", "ref": go, "snapshot": false}));
    let out = s.tool("snapshot", json!({"session": "t", "since": since_of(&full)}));
    assert!(out.contains("*[e") && out.contains("link \"Renamed\"") && out.contains("of 83 lines changed)") && out.len() < 600, "{out}");
    assert!(!out.contains("reset:") && !out.contains("Article number 5 "), "{out}");
}

#[test]
fn another_document_or_revision_resets() {
    let base = serve(vec![("/", links_page()), ("/two", "<!doctype html><title>Two</title><body><button>Next</button></body>".into())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let full = s.tool("snapshot", json!({"session": "t"}));
    let old = since_of(&full);
    let unknown = s.tool("snapshot", json!({"session": "t", "since": "d1:999"}));
    assert!(unknown.contains("reset: ") && unknown.contains("Article number 5 "), "{unknown}");
    s.tool("act", json!({"session": "t", "op": "goto", "url": format!("{base}/two"), "snapshot": false}));
    let out = s.tool("snapshot", json!({"session": "t", "since": old}));
    assert!(out.contains("reset: ") && out.contains("another document") && out.contains("button \"Next\""), "{out}");
}

#[test]
fn a_bad_since_is_an_error() {
    let base = serve(vec![("/", links_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    for bad in [json!({"since": "7"}), json!({"since": "d1:2", "root": "e1"}), json!({"since": "d1:2", "offset": 3})] {
        let mut args = json!({"session": "t"});
        args.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        let (err, text) = s.call("snapshot", args);
        assert!(err && text.contains("since"), "{text}");
    }
}

/// 120 buttons in a list, so that a bound cuts the outline (buttons do not fold, links do).
fn buttons_page() -> String {
    let buttons: String = (0..120).map(|i| format!("<li><button>Action number {i} of the toolbar</button></li>")).collect();
    format!("<!doctype html><title>Tools</title><body><h1>Tools</h1><ul>{buttons}</ul></body>")
}

#[test]
fn max_chars_bounds_the_whole_reply_and_the_cut_line_names_the_rest() {
    let base = serve(vec![("/", buttons_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    for max in [400, 1000, 3000] {
        let out = s.tool("snapshot", json!({"session": "t", "max_chars": max}));
        assert!(out.len() <= max, "{} chars for max {max}: {out}", out.len());
        let cut = out.lines().find(|l| l.contains("lines cut")).unwrap_or_else(|| panic!("no cut line in {out}"));
        assert!(cut.contains("snapshot root=e") && cut.contains("snapshot offset="), "{cut}");
    }
}

#[test]
fn the_cut_line_calls_reach_the_rest() {
    let base = serve(vec![("/", buttons_page())]);
    let mut s = Server::start();
    open(&mut s, &base);
    let out = s.tool("snapshot", json!({"session": "t", "max_chars": 1000}));
    let cut = out.lines().find(|l| l.contains("lines cut")).unwrap();
    let root = cut.split("root=").nth(1).unwrap().split([' ', ',']).next().unwrap().to_string();
    let offset: u64 = cut.split("offset=").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    // The root call gives the container with all its buttons, and it obeys max_chars too.
    let whole = s.tool("snapshot", json!({"session": "t", "root": root, "max_chars": 100_000}));
    assert!(whole.contains("Action number 119 of the toolbar") && !whole.contains("lines cut"), "{whole}");
    let bounded = s.tool("snapshot", json!({"session": "t", "root": root, "max_chars": 800}));
    assert!(bounded.len() <= 800 && bounded.contains("lines cut"), "{bounded}");
    // The offset call starts where the cut began.
    let next = s.tool("snapshot", json!({"session": "t", "offset": offset, "max_chars": 100_000}));
    assert!(next.contains("Action number 119 of the toolbar"), "{next}");
}
