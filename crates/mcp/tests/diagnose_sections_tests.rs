//! `diagnose` reports the render, the console and the network apart, and names the state of the page (`ready`, `empty`, `error(403)`,
//! `blocked(captcha)`, `login`). A failed third-party request does not make a page that rendered a network failure.

#[path = "../../drive/tests/common/mod.rs"]
mod common;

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

    /// The text of the reply of a tool call.
    fn tool(&mut self, name: &str, args: Value) -> String {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        r["result"]["content"][0]["text"].as_str().unwrap().to_string()
    }

    /// Mock a request, then open the page: the route holds for the page that follows.
    fn visit(&mut self, mock: Option<Value>, url: &str) {
        self.tool("open", json!({"url": "about:blank"}));
        if let Some(m) = mock {
            self.tool("route", m);
        }
        self.tool("step", json!({"steps": format!("goto {url}"), "compact": true}));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn pages(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let html = |s: &str| (200, "text/html", s.as_bytes().to_vec());
    match target {
        "/rendered" => html("<!doctype html><body><h1>Shop</h1><p>Welcome back</p><button>Buy</button><img src=https://cdn.third.test/logo.png></body>"),
        "/forbidden" => (403, "text/html", b"<!doctype html><body><p>Forbidden</p></body>".to_vec()),
        "/captcha" => html("<!doctype html><body><iframe src=https://challenges.cloudflare.com/cdn-cgi/challenge-platform/h/b/turnstile></iframe></body>"),
        "/empty" => html("<!doctype html><html><body></body></html>"),
        "/login" => html("<!doctype html><body><form><input type=password name=p></form></body>"),
        "/many" => html("<!doctype html><body><p>Hi</p><img src=/a1.png><img src=/a2.png><img src=/a3.png><img src=/a4.png><img src=/a5.png><img src=/a6.png>\
<script>for (let i = 0; i < 6; i++) console.error('problem number ' + i);</script></body>"),
        _ => (404, "text/plain", b"no".to_vec()),
    }
}

fn abort_third_party() -> Option<Value> {
    Some(json!({"op": "add", "url": "https://cdn.third.test/**", "action": "abort"}))
}

fn last_line(r: &str) -> &str {
    r.lines().find(|l| l.starts_with("verdict:")).unwrap_or("")
}

#[test]
fn a_page_that_rendered_is_not_a_network_failure_when_a_third_party_request_failed() {
    let base = common::serve_route(pages);
    let mut s = Server::start();
    s.visit(abort_third_party(), &format!("{base}/rendered"));
    let r = diag(&mut s, json!({}));
    assert!(r.contains("state: ready"), "{r}");
    assert!(!last_line(&r).starts_with("verdict: network"), "{r}");
    assert!(r.contains("third-party") && r.contains("cdn.third.test"), "{r}");
    assert!(r.chars().count() <= 1500, "{} chars: {r}", r.chars().count());
    // The sections are apart: a subset gives only those.
    let r = diag(&mut s, json!({"sections": ["console"]}));
    assert!(r.contains("console:") && !r.contains("network:") && !r.contains("render:"), "{r}");
}

#[test]
fn a_403_document_is_an_error_state() {
    let base = common::serve_route(pages);
    let mut s = Server::start();
    s.visit(None, &format!("{base}/forbidden"));
    let r = diag(&mut s, json!({}));
    assert!(r.contains("state: error(403)"), "{r}");
}

#[test]
fn a_challenge_frame_is_blocked_by_captcha() {
    let base = common::serve_route(pages);
    let mut s = Server::start();
    s.visit(Some(json!({"op": "add", "url": "https://challenges.cloudflare.com/**", "body": "<p>x</p>", "content_type": "text/html"})), &format!("{base}/captcha"));
    let r = diag(&mut s, json!({}));
    assert!(r.contains("state: blocked(captcha)"), "{r}");
}

#[test]
fn an_empty_body_is_empty_and_a_password_form_is_login() {
    let base = common::serve_route(pages);
    let mut s = Server::start();
    s.visit(None, &format!("{base}/empty"));
    let r = diag(&mut s, json!({}));
    assert!(r.contains("state: empty"), "{r}");
    s.visit(None, &format!("{base}/login"));
    let r = diag(&mut s, json!({}));
    assert!(r.contains("state: login"), "{r}");
}

#[test]
fn max_items_bounds_each_list() {
    let base = common::serve_route(pages);
    let mut s = Server::start();
    s.visit(None, &format!("{base}/many"));
    let items = |r: &str, key: &str| r.lines().filter(|l| l.starts_with("  ") && l.contains(key)).count();
    let r = diag(&mut s, json!({}));
    assert_eq!((items(&r, "/a"), items(&r, "problem number")), (3, 3), "{r}");
    assert!(r.contains("+3 more"), "{r}");
    let r = diag(&mut s, json!({"max_items": 1}));
    assert_eq!((items(&r, "/a"), items(&r, "problem number")), (1, 1), "{r}");
}

#[test]
fn open_and_act_name_the_state_only_when_it_is_not_ready() {
    let base = common::serve_route(pages);
    let mut s = Server::start();
    let r = s.tool("open", json!({"url": format!("{base}/rendered")}));
    assert!(!r.contains("state:"), "{r}");
    let r = s.tool("open", json!({"url": format!("{base}/forbidden")}));
    assert!(r.contains("state: error(403)"), "{r}");
    let r = s.tool("open", json!({"url": format!("{base}/empty")}));
    assert!(r.contains("state: empty"), "{r}");
}

/// `diagnose`, printed with its size (`--nocapture` shows the before/after of the report).
fn diag(s: &mut Server, args: Value) -> String {
    let r = s.tool("diagnose", args);
    println!("--- {} chars\n{r}", r.chars().count());
    r
}
